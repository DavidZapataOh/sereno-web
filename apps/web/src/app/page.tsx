import Image from "next/image";
import night from "../../assets/plates/night-2560.webp";
import { Hero } from "@/components/Hero";
import { SplitRive } from "@/components/SplitRive";
import { Profiles } from "@/components/Profiles";
import { Conversation } from "@/components/Conversation";
import { ThresholdMeter } from "@/components/ThresholdMeter";
import { WaitlistForm } from "@/components/WaitlistForm";
import { Footer } from "@/components/Footer";
import { formatCop } from "@/lib/format";
import { paymentSplit } from "@/lib/payment-split";
import { sampleBindings } from "@/lib/rive-bindings";
import { METER_SAMPLES, SAMPLE } from "@/lib/sample";
import s from "@/components/Sections.module.css";

const PRICES = {
  monthly: 39_900,
  yearly: 299_000,
  founder: 249_000,
};

/** What paying users get. Only promises the product keeps today. */
const INCLUDES = [
  "Tu planilla calculada cada vez que te pagan",
  "Cuánto apartar para la DIAN y un aviso antes de cada fecha",
  "Cuánto te ganaste de verdad, separado de lo de tu negocio",
  "La plata de tus metas apartada, con lo que llevas",
  "Las suscripciones, comisiones e intereses que se te comen la plata",
];

const FAQ = [
  {
    q: "¿Sereno solo sirve para la planilla y la DIAN?",
    a: "No. La planilla es la puerta, y es gratis. Con el plan de pago, Sereno también te dice cuánto te ganaste de verdad cada mes, separado de lo de tu negocio, te cuida la plata de tus metas y te muestra las suscripciones, comisiones e intereses que se te están comiendo la plata.",
  },
  {
    q: "¿Sereno es un banco?",
    a: "No. No captamos, no prestamos ni guardamos plata, y no somos una entidad vigilada por la Superintendencia Financiera. Te ayudamos a saber cuánto es tuyo y cuánto es de la DIAN.",
  },
  {
    q: "¿Me van a pedir claves?",
    a: "Nunca. Sereno nunca te pide claves, códigos ni que transfieras plata. Si alguien lo hace a nombre de Sereno, es una estafa.",
  },
  {
    q: "¿El cálculo es exacto?",
    a: "Es una estimación con la norma vigente, y te mostramos de dónde sale cada cifra. Tu planilla final la liquida tu operador de PILA con tus datos.",
  },
  {
    q: "¿Reemplaza a mi contador?",
    a: "No. Te ayuda a llegar con los números claros todo el año; tu contador puede usarlos.",
  },
  {
    q: "¿Usan IA?",
    a: "Sí, para organizar y explicarte. Los cálculos los hace un motor con la norma escrita, no la IA. Tú decides.",
  },
  {
    q: "¿Qué hacen con mis datos?",
    a: "Para medir no te pedimos nada: el cálculo pasa en tu navegador. Si nos dejas tu número, lo usamos solo para avisarte y lo borramos cuando nos lo pidas.",
  },
];

const BINDINGS = sampleBindings(SAMPLE);

export default function Home() {
  return (
    <>
      <Hero bindings={BINDINGS.hero} />
      <main id="contenido">
        {/* 2 · The pain and the split */}
        <section className={s.bandFirst} aria-labelledby="dolor">
          <h2 id="dolor" className={s.h2}>
            Sabes cuánto te pagan. ¿Sabes cuánto es tuyo?
          </h2>
          <p className={s.lede}>
            Entre la planilla, la retención y la renta, una parte de cada pago
            no es tuya. Cuando entra en la misma cuenta que el mercado y el
            arriendo, es fácil gastártela sin darte cuenta. No es falta de
            orden: la plata que sube y baja es difícil de cuadrar para
            cualquiera.
          </p>
          <SplitRive bindings={BINDINGS.split} split={paymentSplit(SAMPLE)} />
        </section>

        {/* 3 · How you get paid */}
        <section className={s.section} aria-labelledby="perfiles">
          <div className={s.twoCol}>
            <div>
              <h2 id="perfiles" className={s.h2Left}>
                ¿Cómo te pagan a ti?
              </h2>
              <p className={s.body}>
                Con cuenta de cobro, con negocio propio o en dólares. Cada uno
                tiene una pregunta distinta.
              </p>
            </div>
            <Profiles />
          </div>
        </section>

        {/* 4 · Three steps */}
        <section
          id="como-funciona"
          className={s.sectionPeriwinkle}
          aria-labelledby="pasos"
        >
          <h2 id="pasos" className={s.h2}>
            Tres pasos, cero enredos
          </h2>
          <ol className={s.steps}>
            <li className={s.step}>
              <span className={s.stepN} aria-hidden="true">
                1
              </span>
              <h3>Cuéntanos cuánto te pagan</h3>
              <p>
                Lo que facturas al mes. Sin registro, sin cédula ni extractos.
              </p>
            </li>
            <li className={s.step}>
              <span className={s.stepN} aria-hidden="true">
                2
              </span>
              <h3>Ves tus números</h3>
              <p>
                Tu planilla, cuánto te falta para el tope y de dónde sale cada
                cifra.
              </p>
              <p className={`${s.stepExample} num`}>
                <span className={s.chipLight}>Ejemplo</span>
                {formatCop(SAMPLE.total)} de planilla con{" "}
                {formatCop(SAMPLE.income)} al mes en {SAMPLE.year}
              </p>
            </li>
            <li className={s.step}>
              <span className={s.stepN} aria-hidden="true">
                3
              </span>
              <h3>Tú decides</h3>
              <p>Sereno organiza y explica. Nunca mueve tu plata.</p>
            </li>
          </ol>
        </section>

        {/* 5 · How Sereno answers (Rive) */}
        <section className={s.section} aria-labelledby="contesta">
          <Conversation bindings={BINDINGS.chat} titleId="contesta" />
        </section>

        {/* 6 · Meter */}
        <section className={s.sectionMeter} aria-labelledby="medidor">
          <div className={s.twoCol}>
            <div>
              <h2 id="medidor" className={s.h2Left}>
                ¿Cuánto te toca de planilla?
              </h2>
              <p className={s.body}>
                Escribe lo que te pagan al mes. El cálculo pasa aquí mismo, en
                tu celular: no guardamos nada.
              </p>
            </div>
            <ThresholdMeter samples={METER_SAMPLES} />
          </div>
        </section>

        {/* 9 · Pricing */}
        <section id="precio" className={s.section} aria-labelledby="precio-t">
          <h2 id="precio-t" className={s.h2}>
            Un precio, sin letra chica
          </h2>
          <p className={s.ledeCenter}>
            El medidor es gratis. El acompañamiento de todo el año abre pronto;
            estos son los precios de lanzamiento.
          </p>
          <div className={s.prices}>
            <article className={s.price}>
              <h3>Medidor</h3>
              <p className={`${s.priceN} num`}>Gratis</p>
              <p className={s.priceNote}>
                Tu planilla y tu tope de la DIAN, sin registro.
              </p>
              <a className={s.priceLink} href="/medidor">
                Calcular mi planilla
              </a>
            </article>
            <article className={s.price}>
              <h3>Mensual</h3>
              <p className={`${s.priceN} num`}>
                {formatCop(PRICES.monthly)}
                <small> / mes</small>
              </p>
              <p className={s.priceNote}>
                Sereno contigo cada mes, por WhatsApp y en la web.
              </p>
            </article>
            <article className={`${s.price} ${s.priceMain}`}>
              <h3>Anual</h3>
              <p className={`${s.priceN} num`}>
                {formatCop(PRICES.yearly)}
                <small> / año</small>
              </p>
              <p className={`${s.priceNote} num`}>
                Equivale a {formatCop(PRICES.yearly / 12)} al mes.
              </p>
            </article>
            <article className={s.price}>
              <h3>Pase Fundador</h3>
              <p className={`${s.priceN} num`}>
                {formatCop(PRICES.founder)}
                <small> / año</small>
              </p>
              <p className={s.priceNote}>
                Para las primeras 1.000 personas, con el precio congelado
                mientras sigas activo.
              </p>
            </article>
          </div>
          <div className={s.includes}>
            <h3 className={s.includesTitle}>
              Con el plan mensual, el anual o el Pase Fundador, Sereno te dice:
            </h3>
            <ul className={s.includesList}>
              {INCLUDES.map((item) => (
                <li key={item}>
                  <svg viewBox="0 0 20 20" aria-hidden="true">
                    <path
                      d="M4.5 10.5l3.5 3.5 7.5-8"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    />
                  </svg>
                  {item}
                </li>
              ))}
            </ul>
          </div>
          <p className={s.priceFoot}>
            Cuando abra, podrás pagar por Nequi, Bre-B o PSE; te avisaremos
            antes de renovar y podrás cancelar con un mensaje.{" "}
            <a href="#avisame">Avísame cuando abra</a>
          </p>
        </section>

        {/* 10 · FAQ */}
        <section
          id="preguntas"
          className={s.sectionPeriwinkle}
          aria-labelledby="faq"
        >
          <h2 id="faq" className={s.h2}>
            Lo que todos preguntan
          </h2>
          <div className={s.faq}>
            {FAQ.map((f) => (
              <details key={f.q} className={s.qa}>
                <summary>
                  {f.q}
                  <svg viewBox="0 0 20 20" aria-hidden="true">
                    <path
                      d="M5 8l5 5 5-5"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="1.8"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    />
                  </svg>
                </summary>
                <p>{f.a}</p>
              </details>
            ))}
          </div>
        </section>

        {/* 11 · Night closing */}
        <section id="avisame" className={s.closing} aria-labelledby="cierre">
          <Image
            src={night}
            alt=""
            fill
            sizes="100vw"
            quality={75}
            className={s.closingSky}
            placeholder="blur"
          />
          <div className={s.closingInner}>
            <h2 id="cierre" className={s.h2Light}>
              Si te viste aquí, empieza por un número.
            </h2>
            <p className={s.closingSub}>
              Tu planilla y tu tope de la DIAN, gratis y sin registro.
            </p>
            <a className={s.ctaAmber} href="/medidor">
              Calcular mi planilla gratis
            </a>
            <WaitlistForm />
          </div>
        </section>
      </main>
      <Footer />
    </>
  );
}
