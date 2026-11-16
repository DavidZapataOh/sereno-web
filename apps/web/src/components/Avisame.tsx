"use client";

import { useId, useState, type FormEvent } from "react";
import { evento, idAnonimo, primerToque } from "@/lib/analitica";
import s from "./Sections.module.css";

type Estado = "idle" | "enviando" | "listo" | "error";

type Props = {
  /** "apertura": avisar cuando Sereno abra. "recordatorio": además, recordar la fecha de declaración de renta. */
  proposito?: "apertura" | "recordatorio";
  /** Dos últimos dígitos del NIT, solo para el recordatorio. */
  nitDigitos?: string;
};

export function Avisame({ proposito = "apertura", nitDigitos }: Props = {}) {
  const recordar = proposito === "recordatorio";
  const uid = useId();
  const [numero, setNumero] = useState("");
  const [estado, setEstado] = useState<Estado>("idle");
  const [error, setError] = useState("");
  const [acepta, setAcepta] = useState(false);

  async function enviar(e: FormEvent) {
    e.preventDefault();
    const limpio = numero.replace(/\D/g, "");
    if (!/^3\d{9}$/.test(limpio)) {
      setError(
        "Escribe un celular colombiano de 10 dígitos que empiece por 3.",
      );
      setEstado("error");
      evento("form_error", { field: "numero", code: "formato" });
      return;
    }
    if (!acepta) {
      setError("Para avisarte necesitamos que aceptes el aviso de privacidad.");
      setEstado("error");
      evento("form_error", { field: "acepta", code: "sin_consentimiento" });
      return;
    }
    setEstado("enviando");
    setError("");
    try {
      const r = await fetch("/api/avisame", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          numero: limpio,
          acepta,
          toque: primerToque(),
          anon: idAnonimo(),
          recordar,
          nitDigitos: recordar ? nitDigitos : undefined,
        }),
      });
      if (!r.ok) throw new Error();
      evento("waitlist_submitted_client", { proposito });
      setEstado("listo");
    } catch {
      setError("No pudimos guardar tu número. Intenta de nuevo en un momento.");
      setEstado("error");
      evento("form_error", { field: "envio", code: "servidor" });
    }
  }

  if (estado === "listo") {
    return (
      <p className={s.avisameOk} role="status">
        {recordar
          ? "Listo. Te escribimos por WhatsApp antes de tu fecha y cuando Sereno abra."
          : "Listo. Te escribimos por WhatsApp cuando abramos, una sola vez."}
      </p>
    );
  }

  return (
    <form className={s.avisame} onSubmit={enviar} noValidate>
      <label htmlFor={`${uid}-wa`} className={s.avisameLabel}>
        {recordar
          ? "Recuérdame mi fecha por WhatsApp"
          : "Avísame por WhatsApp cuando abra"}
      </label>
      <div className={s.avisameRow}>
        <span className={s.prefix} aria-hidden="true">
          +57
        </span>
        <input
          id={`${uid}-wa`}
          type="tel"
          inputMode="tel"
          autoComplete="tel-national"
          placeholder="300 123 4567"
          className={`${s.avisameInput} num`}
          value={numero}
          onChange={(e) => setNumero(e.target.value)}
          aria-invalid={estado === "error"}
          aria-describedby={`${uid}-nota ${uid}-error`}
        />
        <button className={s.avisameBtn} disabled={estado === "enviando"}>
          {estado === "enviando"
            ? "Guardando…"
            : recordar
              ? "Recordarme"
              : "Avisarme"}
        </button>
      </div>
      <label className={s.avisameCheck}>
        <input
          type="checkbox"
          checked={acepta}
          onChange={(e) => setAcepta(e.target.checked)}
        />
        <span>
          {recordar
            ? "Acepto que Sereno guarde mi celular para recordarme mi fecha de declaración y avisarme cuando abra, según el "
            : "Acepto que Sereno guarde mi celular solo para avisarme cuando abra, según el "}
          <a href="/datos">aviso de privacidad</a>.
        </span>
      </label>
      <p id={`${uid}-error`} className={s.avisameError} role="alert">
        {error}
      </p>
      {/* Prettier would rewrite the space as {" "}, which splits the sentence into extra text nodes and shifts glyph rendering. */}
      {/* prettier-ignore */}
      <p id={`${uid}-nota`} className={s.avisameNota}>
        {recordar ? "Te escribimos antes de tu fecha y cuando Sereno abra." : "Te escribimos una sola vez."} Para borrar tu número, escribe a datos@sereno.finance. Sereno nunca te pide claves, códigos ni que transfieras plata.
      </p>
    </form>
  );
}
