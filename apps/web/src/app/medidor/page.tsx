import type { Metadata } from "next";
import Image from "next/image";
import sky from "../../../assets/plates/sky-v2-2560.webp";
import { Nav } from "@/components/Nav";
import { ThresholdMeter } from "@/components/ThresholdMeter";
import { Footer } from "@/components/Footer";
import { estimate } from "@/lib/estimate";
import { SAMPLE_INCOME } from "@/lib/sample";
import { answer } from "@/lib/server-engine";
import s from "./meter.module.css";

export const metadata: Metadata = {
  title: "¿Cuánto te toca de planilla y de DIAN? · Sereno",
  description:
    "Calcula gratis tu planilla y qué tan cerca estás del tope para declarar, con la norma 2026. Sin registro.",
};

export default async function MeterPage({
  searchParams,
}: PageProps<"/medidor">) {
  const q = await searchParams;
  const raw = Number(String(q["ingreso"] ?? "").replace(/\D/g, ""));
  const income = raw > 0 && raw < 10_000_000_000 ? raw : SAMPLE_INCOME;
  return (
    <>
      <header className={s.top}>
        <Image
          src={sky}
          alt=""
          fill
          // Fetched ahead of the scripts so it paints without waiting for hydration.
          loading="eager"
          fetchPriority="high"
          sizes="100vw"
          className={s.sky}
          placeholder="blur"
        />
        <Nav className={s.nav} cta="waitlist" />
        <h1 className={s.h1}>¿Cuánto te toca de planilla y de DIAN?</h1>
        <ul className={s.chips}>
          <li>Sin registro</li>
          <li>Gratis</li>
          <li>No pedimos cédula ni extractos</li>
        </ul>
      </header>
      <main className={s.main}>
        <ThresholdMeter full initial={estimate(answer, income)} />
        <p className={s.disclaimer}>
          Es una estimación para contratistas con base del 40% y ARL riesgo I.
          Tu planilla final la liquida tu operador de PILA con tus datos.
        </p>
      </main>
      <Footer />
    </>
  );
}
