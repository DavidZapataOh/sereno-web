import type { Metadata } from "next";
import Image from "next/image";
import Link from "next/link";
import sky from "../../../assets/plates/sky-v2-2560.webp";
import { Footer } from "@/components/Footer";
import { Nav } from "@/components/Nav";
import { FILING_YEAR, filingLimits } from "@/lib/estimate";
import { formatCop, formatRate } from "@/lib/format";
import { answer, packages } from "@/lib/server-engine";
import {
  ACTIVITIES,
  TOPICS,
  describe,
  monthOf,
  newest,
  period,
  publish,
  type Parameter,
} from "@/lib/tax-rules";
import page from "../calendario-tributario-2027/tax-calendar.module.css";
import s from "./tax-rules.module.css";

const PUBLISHED = publish(packages());
const YEARS = newest(PUBLISHED);
const { limits: LIMITS } = filingLimits(answer);

/** Each table of presumed costs once, with the first day it holds. */
const COSTS = YEARS.flatMap(({ tax_year, parameters }) =>
  parameters.presumed_costs.map((one) => ({ ...one, tax_year })),
).filter(
  (one, i, all) =>
    JSON.stringify(one.value) !== JSON.stringify(all[i - 1]?.value),
);

export const metadata: Metadata = {
  title: "Las normas que usamos: UVT, salario mínimo, salud y pensión · Sereno",
  description:
    "Cada cifra con la que Sereno calcula tu planilla y tus topes de renta en 2026 y 2027, con la norma que la fija y el enlace para leerla.",
  alternates: { canonical: "/normas" },
  openGraph: {
    title: "Las normas detrás de cada cifra",
    description:
      "UVT, salario mínimo, topes para declarar, salud, pensión y ARL: 2026 y 2027, cada una con su norma.",
    url: "/normas",
  },
};

/** Official scans that somebody on mobile data should know about. */
const HEAVY: Record<string, string> = {
  "https://dapre.presidencia.gov.co/normativa/normativa/LEY%20No.%202646%20DEL%2024%20DICIEMBRE%20DE%202026%201.pdf":
    "108 MB",
};

function Source({ source }: Pick<Parameter, "source">) {
  return (
    <p className={s.source}>
      <a href={source.url} rel="noopener" target="_blank">
        {source.norm}
      </a>
      <small>{source.article}</small>
      {HEAVY[source.url] && <small>El archivo pesa {HEAVY[source.url]}</small>}
    </p>
  );
}

function Cell({ name, year }: { name: string; year: (typeof YEARS)[number] }) {
  const values = year.parameters[name];
  const limit = year.tax_year === FILING_YEAR ? LIMITS[name] : undefined;
  return (
    <div className={s.cell}>
      <h4 className={s.year}>{year.tax_year}</h4>
      {!values && <p className={s.missing}>{missing(name, year.tax_year)}</p>}
      {values?.map((one) => (
        <div key={one.from} className={s.value}>
          {period(one) && <p className={s.period}>{period(one)}</p>}
          <ul className={s.figures}>
            {describe(one.value).map(({ figure, when }) => (
              <li key={figure}>
                <strong className="num">{figure}</strong>
                {when && <span>{when}</span>}
                {limit && (
                  <span className="num">{formatCop(limit.amount)}</span>
                )}
              </li>
            ))}
          </ul>
          <Source source={one.source} />
        </div>
      ))}
    </div>
  );
}

function missing(name: string, year: number) {
  if (name.endsWith("_transition"))
    return "No aplica: la reforma empieza el 1 de abril de 2027.";
  if (name === "uvt") return `La DIAN no ha fijado la de ${year}.`;
  return `Aún no cargamos las reglas de ${year}.`;
}

export default function TaxRulesPage() {
  return (
    <>
      <header className={page.top}>
        <Image
          src={sky}
          alt=""
          fill
          priority
          sizes="100vw"
          className={page.sky}
          placeholder="blur"
        />
        <Nav className={page.nav} />
        <h1 className={page.h1}>Las normas detrás de cada cifra</h1>
        <p className={page.sub}>
          Todo lo que Sereno usa para calcular tu planilla y tus topes, con la
          norma que lo dice.
        </p>
      </header>

      <main className={page.main}>
        <nav className={s.index} aria-label="Temas">
          {TOPICS.map(({ id, title }) => (
            <a key={id} href={`#${id}`}>
              {title}
            </a>
          ))}
          <a href="#costos">Costos presuntos</a>
          <a href="#comprobar">Cómo comprobarlo</a>
        </nav>

        {TOPICS.map(({ id, title, lede, rules }) => (
          <section key={id} className={page.section} aria-labelledby={id}>
            <h2 id={id} className={page.h2}>
              {title}
            </h2>
            <p className={page.lede}>{lede}</p>
            <div className={s.rules}>
              {Object.entries(rules).map(([name, rule]) => (
                <article key={name} className={s.rule}>
                  <div>
                    <h3 className={s.name}>{rule.name}</h3>
                    {rule.note && <p className={s.note}>{rule.note}</p>}
                  </div>
                  {YEARS.map((year) => (
                    <Cell key={year.id} name={name} year={year} />
                  ))}
                </article>
              ))}
            </div>
          </section>
        ))}

        <section className={page.section} aria-labelledby="costos">
          <h2 id="costos" className={page.h2}>
            Costos presuntos por actividad
          </h2>
          <p className={page.lede}>
            Si trabajas por cuenta propia y no pruebas tus costos, la ley te
            deja restar este porcentaje de tus ingresos. No aplica a los
            contratos de servicios personales. El transporte de carga por
            carretera tiene una tabla propia que todavía no usamos.
          </p>
          <div
            className={s.scroll}
            tabIndex={0}
            role="region"
            aria-labelledby="costos"
          >
            <table className={page.table}>
              <thead>
                <tr>
                  <th scope="col">Actividad</th>
                  {COSTS.map(({ tax_year, from, source }) => (
                    <th key={from} scope="col">
                      Desde {monthOf(from)} de {tax_year}
                      <Source source={source} />
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {Object.entries(ACTIVITIES).map(([key, name]) => (
                  <tr key={key}>
                    <th scope="row">{name}</th>
                    {COSTS.map(({ from, value }) => {
                      const rates = (
                        value as { by_activity: Record<string, number> }
                      ).by_activity;
                      return (
                        <td key={from} className="num">
                          {formatRate(rates[key] ?? rates.rest)}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section className={page.section} aria-labelledby="comprobar">
          <h2 id="comprobar" className={page.h2}>
            Cómo comprobarlo
          </h2>
          <p className={page.text}>
            Estos son los archivos exactos con los que calcula Sereno. Cada uno
            tiene una huella: si alguien cambia una sola cifra, la huella
            también cambia. Puedes descargar el archivo y sacarla tú con
            cualquier programa que calcule SHA-256.
          </p>
          <ul className={s.files}>
            {PUBLISHED.map(({ file, tax_year, revision, hash }) => (
              <li key={file}>
                <a href={`/normas/${file}`} download>
                  Reglas de {tax_year}, versión {revision}
                </a>
                <code>{hash}</code>
              </li>
            ))}
          </ul>
          <p className={page.note}>
            ¿Ves algo que no coincide con la norma? Escríbenos a{" "}
            <a href="mailto:datos@sereno.finance">datos@sereno.finance</a>. Para
            ver estas cifras con tu ingreso, usa el{" "}
            <Link href="/medidor">medidor gratis</Link>.
          </p>
        </section>
      </main>
      <Footer />
    </>
  );
}
