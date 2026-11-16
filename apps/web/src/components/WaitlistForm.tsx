"use client";

import { useId, useState, type FormEvent } from "react";
import { track, anonymousId, firstTouch } from "@/lib/analytics";
import s from "./Sections.module.css";

type Status = "idle" | "sending" | "done" | "error";

type Props = {
  /** "launch": notify when Sereno opens. "reminder": also remind the income tax filing date. */
  purpose?: "launch" | "reminder";
  /** Last two digits of the NIT, only for the reminder. */
  nitLastTwoDigits?: string;
};

export function WaitlistForm({
  purpose = "launch",
  nitLastTwoDigits,
}: Props = {}) {
  const remind = purpose === "reminder";
  const uid = useId();
  const [phone, setPhone] = useState("");
  const [status, setStatus] = useState<Status>("idle");
  const [error, setError] = useState("");
  const [consent, setConsent] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    const digits = phone.replace(/\D/g, "");
    if (!/^3\d{9}$/.test(digits)) {
      setError(
        "Escribe un celular colombiano de 10 dígitos que empiece por 3.",
      );
      setStatus("error");
      track("form_error", { field: "phone", code: "invalid_format" });
      return;
    }
    if (!consent) {
      setError("Para avisarte necesitamos que aceptes el aviso de privacidad.");
      setStatus("error");
      track("form_error", { field: "consent", code: "missing_consent" });
      return;
    }
    setStatus("sending");
    setError("");
    try {
      const r = await fetch("/api/waitlist", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          phone: digits,
          consent,
          firstTouch: firstTouch(),
          anonymousId: anonymousId(),
          remind,
          nitLastTwoDigits: remind ? nitLastTwoDigits : undefined,
        }),
      });
      if (!r.ok) throw new Error();
      track("waitlist_submitted_client", { purpose });
      setStatus("done");
    } catch {
      setError("No pudimos guardar tu número. Intenta de nuevo en un momento.");
      setStatus("error");
      track("form_error", { field: "submit", code: "server_error" });
    }
  }

  if (status === "done") {
    return (
      <p className={s.waitlistSuccess} role="status">
        {remind
          ? "Listo. Te escribimos por WhatsApp antes de tu fecha y cuando Sereno abra."
          : "Listo. Te escribimos por WhatsApp cuando abramos, una sola vez."}
      </p>
    );
  }

  return (
    <form className={s.waitlist} onSubmit={submit} noValidate>
      <label htmlFor={`${uid}-wa`} className={s.waitlistLabel}>
        {remind
          ? "Recuérdame mi fecha por WhatsApp"
          : "Avísame por WhatsApp cuando abra"}
      </label>
      <div className={s.waitlistRow}>
        <span className={s.prefix} aria-hidden="true">
          +57
        </span>
        <input
          id={`${uid}-wa`}
          type="tel"
          inputMode="tel"
          autoComplete="tel-national"
          placeholder="300 123 4567"
          className={`${s.waitlistInput} num`}
          value={phone}
          onChange={(e) => setPhone(e.target.value)}
          aria-invalid={status === "error"}
          aria-describedby={`${uid}-nota ${uid}-error`}
        />
        <button className={s.waitlistButton} disabled={status === "sending"}>
          {status === "sending"
            ? "Guardando…"
            : remind
              ? "Recordarme"
              : "Avisarme"}
        </button>
      </div>
      <label className={s.waitlistConsent}>
        <input
          type="checkbox"
          checked={consent}
          onChange={(e) => setConsent(e.target.checked)}
        />
        <span>
          {remind
            ? "Acepto que Sereno guarde mi celular para recordarme mi fecha de declaración y avisarme cuando abra, según el "
            : "Acepto que Sereno guarde mi celular solo para avisarme cuando abra, según el "}
          <a href="/datos">aviso de privacidad</a>.
        </span>
      </label>
      <p id={`${uid}-error`} className={s.waitlistError} role="alert">
        {error}
      </p>
      {/* Prettier would rewrite the space as {" "}, which splits the sentence into extra text nodes and shifts glyph rendering. */}
      {/* prettier-ignore */}
      <p id={`${uid}-nota`} className={s.waitlistNote}>
        {remind ? "Te escribimos antes de tu fecha y cuando Sereno abra." : "Te escribimos una sola vez."} Para borrar tu número, escribe a datos@sereno.finance. Sereno nunca te pide claves, códigos ni que transfieras plata.
      </p>
    </form>
  );
}
