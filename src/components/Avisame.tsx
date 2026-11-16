"use client";

import { useState, type FormEvent } from "react";
import { evento, idAnonimo, primerToque } from "@/lib/analitica";
import s from "./Sections.module.css";

type Estado = "idle" | "enviando" | "listo" | "error";

export function Avisame() {
  const [numero, setNumero] = useState("");
  const [estado, setEstado] = useState<Estado>("idle");
  const [error, setError] = useState("");
  const [acepta, setAcepta] = useState(false);

  async function enviar(e: FormEvent) {
    e.preventDefault();
    const limpio = numero.replace(/\D/g, "");
    if (!/^3\d{9}$/.test(limpio)) {
      setError("Escribe un celular colombiano de 10 dígitos que empiece por 3.");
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
        body: JSON.stringify({ numero: limpio, acepta, toque: primerToque(), anon: idAnonimo() }),
      });
      if (!r.ok) throw new Error();
      evento("waitlist_submitted_client");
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
        Listo. Te escribimos por WhatsApp cuando abramos, una sola vez.
      </p>
    );
  }

  return (
    <form className={s.avisame} onSubmit={enviar} noValidate>
      <label htmlFor="wa" className={s.avisameLabel}>
        Avísame por WhatsApp cuando abra
      </label>
      <div className={s.avisameRow}>
        <span className={s.prefix} aria-hidden="true">+57</span>
        <input
          id="wa"
          type="tel"
          inputMode="tel"
          autoComplete="tel-national"
          placeholder="300 123 4567"
          className={`${s.avisameInput} num`}
          value={numero}
          onChange={(e) => setNumero(e.target.value)}
          aria-invalid={estado === "error"}
          aria-describedby="wa-nota wa-error"
        />
        <button className={s.avisameBtn} disabled={estado === "enviando"}>
          {estado === "enviando" ? "Guardando…" : "Avisarme"}
        </button>
      </div>
      <label className={s.avisameCheck}>
        <input type="checkbox" checked={acepta} onChange={(e) => setAcepta(e.target.checked)} />
        <span>
          Acepto que Sereno guarde mi celular solo para avisarme cuando abra, según el{" "}
          <a href="/datos">aviso de privacidad</a>.
        </span>
      </label>
      <p id="wa-error" className={s.avisameError} role="alert">
        {error}
      </p>
      <p id="wa-nota" className={s.avisameNota}>
        Te escribimos una sola vez. Para borrar tu número, escribe a datos@sereno.finance. Sereno nunca te pide claves,
        códigos ni que transfieras plata.
      </p>
    </form>
  );
}
