"use client";

import { useMemo, useRef, useState } from "react";
import { formatLongDate, incomeTaxDeadline } from "@/lib/tax-calendar";
import { track } from "@/lib/analytics";
import { WaitlistForm } from "./WaitlistForm";
import s from "@/app/calendario-tributario-2027/calendario.module.css";

const ANIO = 2027;

/** Días entre hoy (hora de Colombia) y la fecha límite. */
function diasHasta(fecha: Date): number {
  const hoyCo = new Date(Date.now() - 5 * 3_600_000);
  const hoy = Date.UTC(
    hoyCo.getUTCFullYear(),
    hoyCo.getUTCMonth(),
    hoyCo.getUTCDate(),
  );
  return Math.round((fecha.getTime() - hoy) / 86_400_000);
}

/** Evento de calendario de todo el día, con aviso una semana antes. */
function ics(fecha: Date, dos: string): string {
  const d = fecha.toISOString().slice(0, 10).replaceAll("-", "");
  const sig = new Date(fecha.getTime() + 86_400_000)
    .toISOString()
    .slice(0, 10)
    .replaceAll("-", "");
  const lineas = [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Sereno//Calendario tributario 2027//ES",
    "BEGIN:VEVENT",
    `UID:renta-${ANIO}-${dos}@sereno.finance`,
    `DTSTAMP:${new Date().toISOString().replace(/[-:]/g, "").slice(0, 15)}Z`,
    `DTSTART;VALUE=DATE:${d}`,
    `DTEND;VALUE=DATE:${sig}`,
    `SUMMARY:Vence mi declaración de renta (NIT terminado en ${dos})`,
    "DESCRIPTION:Fecha límite para presentar y pagar la declaración de renta del año gravable 2026. Calculada por sereno.finance con el Decreto 2229 de 2023.",
    "BEGIN:VALARM",
    "TRIGGER:-P7D",
    "ACTION:DISPLAY",
    "DESCRIPTION:Tu declaración de renta vence en una semana",
    "END:VALARM",
    "END:VEVENT",
    "END:VCALENDAR",
  ];
  return (
    "data:text/calendar;charset=utf-8," +
    encodeURIComponent(lineas.join("\r\n"))
  );
}

export function BuscadorFecha() {
  const [dos, setDos] = useState("");
  const registrado = useRef("");
  const fecha = useMemo(
    () => (dos.length === 2 ? incomeTaxDeadline(ANIO, dos) : null),
    [dos],
  );
  const dias = fecha ? diasHasta(fecha) : 0;

  function cambiar(v: string) {
    const limpio = v.replace(/\D/g, "").slice(0, 2);
    setDos(limpio);
    if (limpio.length === 2 && registrado.current !== limpio) {
      registrado.current = limpio;
      track("tax_calendar_date_checked", {
        month:
          incomeTaxDeadline(ANIO, limpio)?.getUTCMonth() === 7
            ? "august"
            : incomeTaxDeadline(ANIO, limpio)?.getUTCMonth() === 8
              ? "september"
              : "october",
      });
    }
  }

  return (
    <div className={s.buscador}>
      <label className={s.label} htmlFor="nit">
        Escribe los dos últimos dígitos de tu NIT
      </label>
      <p className={s.ayuda} id="nit-ayuda">
        Si eres persona natural, tu NIT es tu número de cédula, sin el dígito de
        verificación.
      </p>
      <input
        id="nit"
        className={`${s.input} num`}
        inputMode="numeric"
        autoComplete="off"
        placeholder="47"
        maxLength={2}
        value={dos}
        onChange={(e) => cambiar(e.target.value)}
        aria-describedby="nit-ayuda"
      />

      <div className={s.resultado} aria-live="polite">
        {fecha ? (
          <>
            <p className={s.resLabel}>Tu declaración de renta vence el</p>
            <p className={s.resFecha}>{formatLongDate(fecha)}</p>
            <p className={s.resDias}>
              {dias > 0
                ? `Faltan ${dias} días.`
                : dias === 0
                  ? "Es hoy."
                  : "Esa fecha ya pasó."}{" "}
              Puedes declarar antes; después de esa fecha hay sanción.
            </p>
            <a
              className={s.ics}
              href={ics(fecha, dos)}
              download={`renta-2027-nit-${dos}.ics`}
              onClick={() => track("tax_calendar_ics_downloaded")}
            >
              Agregar a mi calendario
            </a>
            <div className={s.recordatorio}>
              <WaitlistForm purpose="reminder" nitLastTwoDigits={dos} />
            </div>
          </>
        ) : (
          <p className={s.vacio}>
            Aquí aparece tu fecha exacta para declarar en 2027.
          </p>
        )}
      </div>
    </div>
  );
}
