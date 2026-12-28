import type { Metadata } from "next";
import Image from "next/image";
import Link from "next/link";
import sky from "../../../assets/plates/sky-v2-2560.webp";
import { FilingCheck } from "@/components/FilingCheck";
import { Footer } from "@/components/Footer";
import { Nav } from "@/components/Nav";
import top from "../medidor/meter.module.css";
import s from "./filing.module.css";

export const metadata: Metadata = {
  title: "¿Me toca declarar renta en 2027? · Sereno",
  description:
    "Revisa gratis los cinco topes de la DIAN con tus cifras de 2026 y mira qué parte de lo que entró a tus cuentas de verdad ganaste. Sin registro.",
  alternates: { canonical: "/debo-declarar" },
  openGraph: {
    title: "¿Me toca declarar renta en 2027?",
    description:
      "Revisa gratis los cinco topes de la DIAN con tus cifras de 2026. Sin registro.",
    url: "/debo-declarar",
  },
};

const DIAN = "https://normograma.dian.gov.co/dian/compilacion/docs";

const QUESTIONS = [
  {
    question: "¿Lo que entra a Nequi o Daviplata cuenta?",
    answer:
      "Sí. La norma suma las consignaciones y los depósitos del año sin distinguir en dónde los tienes, y esas entidades también le reportan a la DIAN.",
    norms: [
      [
        "Resolución DIAN 227 de 2025, art. 1.3.3.1.1",
        `${DIAN}/resolucion_dian_0227_2025.htm`,
      ],
    ],
  },
  {
    question: "Me hicieron un préstamo. ¿Eso me puede poner a declarar?",
    answer:
      "Sí, si con esa plata pasas el tope de consignaciones. No es un ingreso, pero la norma suma todo lo que entra, también los avances de la tarjeta.",
    norms: [
      ["Oficio DIAN 28264 de 2019", `${DIAN}/oficio_dian_28264_2019.htm`],
    ],
  },
  {
    question: "¿Pasar plata entre mis propias cuentas suma?",
    answer:
      "Sí. La DIAN dijo en 2007 que esos traslados se acumulan. En 2019 aceptó que no los sumes si pruebas que es la misma plata y que la moviste dentro del mismo banco. Por prudencia, aquí los contamos todos.",
    norms: [
      [
        "Concepto DIAN 3343 de 2007",
        `${DIAN}/concepto_tributario_dian_0003343_2007.htm`,
      ],
      ["Oficio DIAN 28264 de 2019", `${DIAN}/oficio_dian_28264_2019.htm`],
    ],
  },
  {
    question:
      "Me pagan en dólares y me cobran comisión. ¿Qué cuento como ingreso?",
    answer:
      "Lo que te pagaron antes de comisiones y retenciones, con la TRM del día en que lo recibiste. La comisión es un costo, y los costos se restan después. Si más tarde cambias esos dólares a una tasa mejor, esa ganancia también es ingreso.",
    norms: [
      [
        "Estatuto Tributario, arts. 26 y 288",
        "http://www.secretariasenado.gov.co/senado/basedoc/estatuto_tributario.html",
      ],
      [
        "Concepto DIAN 3083 de 2026, sobre las retenciones",
        `${DIAN}/oficio_dian_3083_2026.htm`,
      ],
    ],
  },
  {
    question: "¿La tarjeta de crédito cuenta dos veces?",
    answer:
      "No está claro. La tarjeta tiene su propio tope, y en 2008 la DIAN dijo que va aparte del de compras. Pero la ley habla del total de compras y consumos. Aquí la contamos en los dos y te avisamos si eso es lo único que te hace pasar.",
    norms: [
      [
        "Estatuto Tributario, art. 594-3",
        "http://www.secretariasenado.gov.co/senado/basedoc/estatuto_tributario.html",
      ],
      ["Oficio DIAN 107301 de 2008", `${DIAN}/oficio_dian_107301_2008.htm`],
    ],
  },
  {
    question: "Vendí mi carro. ¿Cuenta?",
    answer:
      "No suma en el tope de ingresos si el carro era tuyo para usarlo y no para venderlo. Pero si te lo pagaron en una cuenta, suma en el de consignaciones. Y si te toca declarar, la venta va en la declaración.",
    norms: [
      [
        "Decreto 1625 de 2016, art. 1.6.1.13.2.7",
        `${DIAN}/decreto_1625_2016.htm`,
      ],
    ],
  },
];

export default function FilingPage() {
  return (
    <>
      <header className={top.top}>
        <Image
          src={sky}
          alt=""
          fill
          // Fetched ahead of the scripts so it paints without waiting for hydration.
          loading="eager"
          fetchPriority="high"
          sizes="100vw"
          className={top.sky}
          placeholder="blur"
        />
        <Nav className={top.nav} cta="waitlist" />
        <h1 className={top.h1}>¿Me toca declarar renta en 2027?</h1>
        <ul className={top.chips}>
          <li>Sin registro</li>
          <li>Gratis</li>
          <li>Tus cifras no salen de tu equipo</li>
        </ul>
      </header>
      <main className={s.main}>
        <FilingCheck />
        <p className={s.disclaimer}>
          Es para personas que viven en Colombia, por lo que pasó en 2026. Es
          una guía con las cifras que escribes y no reemplaza la revisión de tu
          caso. Cada tope sale de{" "}
          <Link href="/normas#declarar">las normas que usamos</Link>.
        </p>
        <section className={s.questions} aria-labelledby="preguntas">
          <h2 id="preguntas">Las dudas que más se repiten</h2>
          {QUESTIONS.map(({ question, answer, norms }) => (
            <details key={question}>
              <summary>{question}</summary>
              <p>{answer}</p>
              <p>
                {norms.map(([norm, url]) => (
                  <a key={url} href={url} target="_blank" rel="noopener">
                    {norm}
                  </a>
                ))}
              </p>
            </details>
          ))}
        </section>
      </main>
      <Footer />
    </>
  );
}
