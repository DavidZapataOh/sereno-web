"use client";

import { useMemo, useRef, useState } from "react";
import { formatLongDate, incomeTaxDeadline } from "@/lib/tax-calendar";
import { track } from "@/lib/analytics";
import { WaitlistForm } from "./WaitlistForm";
import s from "@/app/calendario-tributario-2027/tax-calendar.module.css";

const YEAR = 2027;

/** Days between today (Colombia time) and the deadline. */
function daysUntil(deadline: Date): number {
  const nowCo = new Date(Date.now() - 5 * 3_600_000);
  const today = Date.UTC(
    nowCo.getUTCFullYear(),
    nowCo.getUTCMonth(),
    nowCo.getUTCDate(),
  );
  return Math.round((deadline.getTime() - today) / 86_400_000);
}

/** All-day calendar event with an alarm one week before. */
function ics(deadline: Date, digits: string): string {
  const d = deadline.toISOString().slice(0, 10).replaceAll("-", "");
  const next = new Date(deadline.getTime() + 86_400_000)
    .toISOString()
    .slice(0, 10)
    .replaceAll("-", "");
  const lines = [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Sereno//Calendario tributario 2027//ES",
    "BEGIN:VEVENT",
    `UID:renta-${YEAR}-${digits}@sereno.finance`,
    `DTSTAMP:${new Date().toISOString().replace(/[-:]/g, "").slice(0, 15)}Z`,
    `DTSTART;VALUE=DATE:${d}`,
    `DTEND;VALUE=DATE:${next}`,
    `SUMMARY:Vence mi declaración de renta (NIT terminado en ${digits})`,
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
    "data:text/calendar;charset=utf-8," + encodeURIComponent(lines.join("\r\n"))
  );
}

export function DeadlineFinder() {
  const [digits, setDigits] = useState("");
  const tracked = useRef("");
  const deadline = useMemo(
    () => (digits.length === 2 ? incomeTaxDeadline(YEAR, digits) : null),
    [digits],
  );
  const days = deadline ? daysUntil(deadline) : 0;

  function change(v: string) {
    const clean = v.replace(/\D/g, "").slice(0, 2);
    setDigits(clean);
    if (clean.length === 2 && tracked.current !== clean) {
      tracked.current = clean;
      track("tax_calendar_date_checked", {
        month:
          incomeTaxDeadline(YEAR, clean)?.getUTCMonth() === 7
            ? "august"
            : incomeTaxDeadline(YEAR, clean)?.getUTCMonth() === 8
              ? "september"
              : "october",
      });
    }
  }

  return (
    <div className={s.finder}>
      <label className={s.label} htmlFor="nit">
        Escribe los dos últimos dígitos de tu NIT
      </label>
      <p className={s.help} id="nit-ayuda">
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
        value={digits}
        onChange={(e) => change(e.target.value)}
        aria-describedby="nit-ayuda"
      />

      <div className={s.result} aria-live="polite">
        {deadline ? (
          <>
            <p className={s.resultLabel}>Tu declaración de renta vence el</p>
            <p className={s.resultDate}>{formatLongDate(deadline)}</p>
            <p className={s.resultDays}>
              {days > 0
                ? `Faltan ${days} días.`
                : days === 0
                  ? "Es hoy."
                  : "Esa fecha ya pasó."}{" "}
              Puedes declarar antes; después de esa fecha hay sanción.
            </p>
            <a
              className={s.ics}
              href={ics(deadline, digits)}
              download={`renta-2027-nit-${digits}.ics`}
              onClick={() => track("tax_calendar_ics_downloaded")}
            >
              Agregar a mi calendario
            </a>
            <div className={s.reminder}>
              <WaitlistForm purpose="reminder" nitLastTwoDigits={digits} />
            </div>
          </>
        ) : (
          <p className={s.empty}>
            Aquí aparece tu fecha exacta para declarar en 2027.
          </p>
        )}
      </div>
    </div>
  );
}
