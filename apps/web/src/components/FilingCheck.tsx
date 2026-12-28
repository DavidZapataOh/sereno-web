"use client";

import Link from "next/link";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { track } from "@/lib/analytics";
import type { Engine } from "@/lib/estimate";
import {
  type Answers,
  FIELDS,
  type Field,
  type Filing,
  filing,
} from "@/lib/filing";
import { formatCop, formatNumber, formatPercent } from "@/lib/format";
import { loadEngine } from "@/lib/load-engine";
import s from "./FilingCheck.module.css";

type Question = { field: Field; label: string; short: string; help?: string };

const GROUPS: { title: string; note?: string; questions: Question[] }[] = [
  {
    title: "Lo que ganaste",
    questions: [
      {
        field: "income",
        label: "¿Cuánto ganaste en todo 2026?",
        short: "lo que ganaste",
        help: "Sueldo, honorarios, ventas, arriendos, pensión, intereses, dividendos, herencias y donaciones, antes de descuentos, retenciones y comisiones. Los dólares van con la TRM del día en que los recibiste. No cuentes préstamos, premios de loterías o apuestas, ni la venta de cosas que eran para tu uso, como tu carro o tu casa.",
      },
    ],
  },
  {
    title: "Lo que entró a tus cuentas",
    note: "Bancos, Nequi, Daviplata y parecidos. Para este tope se suma todo lo que entra, aunque no lo hayas ganado. Si algo no te pasó, escribe 0.",
    questions: [
      {
        field: "deposited",
        label: "De lo que ganaste, ¿cuánto te consignaron?",
        short: "lo que te consignaron",
        help: "Si lo dejas vacío, contamos todo lo que ganaste.",
      },
      {
        field: "transfers",
        label: "¿Cuánto pasaste entre tus propias cuentas?",
        short: "lo que pasaste entre tus cuentas",
        help: "Por ejemplo, del banco a Nequi. Cada vez que entra a otra cuenta tuya, suma.",
      },
      {
        field: "loans",
        label: "¿Cuánto te prestaron?",
        short: "lo que te prestaron",
        help: "Préstamos del banco, de la familia o avances de la tarjeta que entraron a tu cuenta.",
      },
      {
        field: "others",
        label: "¿Qué otra plata entró?",
        short: "la otra plata que entró",
        help: "La venta de un carro o una casa, plata que te devolvieron o que recibiste para otra persona. Suma también lo que metiste en CDT y otras inversiones; renovar un CDT no cuenta.",
      },
    ],
  },
  {
    title: "Lo que gastaste",
    note: "Hay un tope para la tarjeta de crédito y otro para el total de compras y consumos. Por prudencia, contamos la tarjeta en los dos.",
    questions: [
      {
        field: "card",
        label: "¿Cuánto gastaste con tarjeta de crédito?",
        short: "lo que gastaste con tarjeta",
      },
      {
        field: "purchases",
        label: "¿Y sin tarjeta de crédito?",
        short: "tus otras compras",
        help: "Todo lo que compraste y consumiste: mercado, arriendo, servicios, colegio, viajes, y compras grandes como un carro o una casa, aunque las pagaras con un crédito.",
      },
    ],
  },
  {
    title: "Lo que tienes",
    questions: [
      {
        field: "equity",
        label: "¿Cuánto vale todo lo tuyo al 31 de diciembre de 2026?",
        short: "lo que tienes",
        help: "Casa, carro, ahorros, inversiones y plata que te deben, en Colombia o afuera, sin restar tus deudas. La casa va por el valor más alto entre lo que te costó y el avalúo catastral o el del impuesto predial, no el comercial; el carro, por lo que te costó.",
      },
    ],
  },
];

const SHORT = Object.fromEntries(
  GROUPS.flatMap(({ questions }) => questions.map((q) => [q.field, q.short])),
);

const LIMITS: Record<string, string> = {
  filing_income: "Ingresos",
  filing_deposits: "Consignaciones",
  filing_card_spending: "Tarjeta de crédito",
  filing_purchases: "Compras en total",
  filing_equity: "Patrimonio",
};

const SOURCES: Record<keyof Filing["sources"], string> = {
  deposited: "Lo que ganaste",
  transfers: "Entre tus cuentas",
  loans: "Préstamos",
  others: "Otra plata",
};

const VERDICTS: Record<Filing["verdict"], string> = {
  yes: "Te toca declarar",
  maybe: "Puede que te toque declarar",
  no: "No te toca declarar",
  simple: "No presentas esta declaración",
  unknown: "Aún falta para saberlo",
};

const list = new Intl.ListFormat("es-CO", { type: "conjunction" });

function explain({ verdict, limits, missing, vatResponsible }: Filing) {
  const named = (some: Filing["limits"]) =>
    list.format(some.map((limit) => LIMITS[limit.name].toLowerCase()));
  if (verdict === "simple")
    return "Quien está en el régimen simple presenta la declaración anual de ese régimen.";
  if (verdict === "maybe")
    return "Solo pasas el tope de compras si sumamos lo que pagaste con tarjeta de crédito. En 2008 la DIAN dijo que la tarjeta va aparte, pero la ley habla del total de compras. Por prudencia, tómalo como un sí.";
  if (verdict === "yes") {
    const over = limits.filter((limit) => limit.exceeded);
    const why = [
      vatResponsible && "eres responsable de IVA",
      over.length > 0 && `llegaste al tope de ${named(over)}`,
    ].filter((reason) => reason !== false);
    return `Porque ${list.format(why)}. Declarar no es lo mismo que pagar: el impuesto se calcula después, sobre tus ingresos menos lo que la ley deja restar.`;
  }
  if (verdict === "unknown")
    return `Con lo que llevas no pasas ningún tope. Falta ${list.format(missing.map((field) => SHORT[field]))}.`;
  const near = limits.filter((limit) => limit.near);
  return near.length
    ? `Con estas cifras no pasas ningún tope, pero estás cerca en ${named(near)}. Revísalas con tus extractos.`
    : "Con estas cifras no pasas ninguno de los cinco topes.";
}

const DIGITS = 12;
const digits = (text: string) => text.replace(/\D/g, "").slice(0, DIGITS);

/** Groups the figure by thousands, leaving the cursor by the same digit. */
function group(input: HTMLInputElement, how: string, previous: number | null) {
  const cut = input.selectionStart ?? input.value.length;
  let before = digits(input.value.slice(0, cut));
  let after = digits(input.value.slice(cut));
  // What is copied from a bank statement may bring cents.
  const cents =
    /^insertFrom/.test(how) && /[.,](\d{1,2})\s*$/.exec(input.value);
  if (cents) {
    before = digits(input.value.slice(0, Math.min(cut, cents.index)));
    after = digits(input.value.slice(cut, Math.max(cut, cents.index)));
  }
  // Deleting only the dot between thousands deletes the digit next to it.
  if (/^delete/.test(how) && Number(before + after) === previous) {
    if (how === "deleteContentForward") after = after.slice(1);
    else before = before.slice(0, -1);
  }
  const typed = digits(before + after);
  input.value = typed && formatNumber(Number(typed));
  let cursor = input.value.length;
  for (let left = after.length; left > 0 && cursor > 0;)
    if (/\d/.test(input.value[--cursor])) left--;
  input.setSelectionRange(cursor, cursor);
}

function read(form: HTMLFormElement): Answers {
  const data = new FormData(form);
  const amount = (field: Field) => {
    const typed = digits(String(data.get(field)));
    return typed ? Number(typed) : null;
  };
  return {
    ...(Object.fromEntries(
      FIELDS.map((field) => [field, amount(field)]),
    ) as Record<Field, number | null>),
    vatResponsible: data.has("vat"),
    simpleRegime: data.has("simple"),
  };
}

const isEmpty = (answers: Answers) =>
  !answers.vatResponsible &&
  !answers.simpleRegime &&
  FIELDS.every((field) => answers[field] === null);

/** Whether somebody must file for 2026, by all that the law looks at. */
export function FilingCheck() {
  const form = useRef<HTMLFormElement>(null);
  const [answers, setAnswers] = useState<Answers | null>(null);
  const [engine, setEngine] = useState<Engine | null>(null);
  const [failed, setFailed] = useState(false);
  const started = useRef(false);

  function load() {
    if (engine) return;
    setFailed(false);
    loadEngine().then(
      (loaded) => setEngine(() => loaded),
      () => setFailed(true),
    );
  }

  // The form keeps what is typed, so what was written before React took over, or restored by the
  // browser, counts too.
  useEffect(() => {
    const id = requestAnimationFrame(() => {
      const found = read(form.current!);
      if (isEmpty(found)) return;
      setAnswers(found);
      loadEngine().then(
        (loaded) => setEngine(() => loaded),
        () => setFailed(true),
      );
    });
    return () => cancelAnimationFrame(id);
  }, []);

  function onInput(event: FormEvent<HTMLFormElement>) {
    const input = event.target as HTMLInputElement;
    if (input.type === "text") {
      group(
        input,
        (event.nativeEvent as InputEvent).inputType ?? "",
        answers?.[input.name as Field] ?? null,
      );
    }
    load();
    const found = read(event.currentTarget);
    setAnswers(isEmpty(found) ? null : found);
    if (started.current) return;
    started.current = true;
    track("filing_check_started");
  }

  const result = engine && answers ? filing(engine, answers) : null;
  const known = result !== null && result.verdict !== "unknown";
  useEffect(() => {
    if (!known || !started.current) return;
    const id = setTimeout(() => track("filing_check_completed"), 1200);
    return () => clearTimeout(id);
  }, [known]);

  return (
    // Neither analytics nor recordings see what is typed or answered here.
    <div className={`ph-no-capture ${s.check}`}>
      <form
        ref={form}
        className={s.form}
        autoComplete="off"
        onInput={onInput}
        onFocus={load}
        onSubmit={(event) => event.preventDefault()}
      >
        {GROUPS.map(({ title, note, questions }) => (
          <fieldset key={title} className={s.group}>
            <legend>{title}</legend>
            {note && <p className={s.note}>{note}</p>}
            {questions.map(({ field, label, help }) => (
              <div key={field} className={s.question}>
                <label htmlFor={field}>{label}</label>
                <div className={s.amount}>
                  <span aria-hidden="true">$</span>
                  <input
                    id={field}
                    name={field}
                    type="text"
                    inputMode="numeric"
                    className="num"
                    placeholder={
                      field === "deposited" && answers?.income
                        ? formatNumber(answers.income)
                        : undefined
                    }
                    aria-describedby={help && `${field}-help`}
                  />
                </div>
                {help && (
                  <p id={`${field}-help`} className={s.help}>
                    {help}
                  </p>
                )}
              </div>
            ))}
          </fieldset>
        ))}
        <fieldset className={s.group}>
          <legend>Tu RUT en 2026</legend>
          <p className={s.note}>
            Cuenta cómo estabas en 2026, aunque hoy tu RUT diga otra cosa. Si no
            tenías RUT, no marques nada.
          </p>
          <label className={s.option}>
            <input type="checkbox" name="vat" />
            <span>Fui responsable de IVA en 2026 (código 48)</span>
          </label>
          <label className={s.option}>
            <input type="checkbox" name="simple" />
            <span>Estuve en el régimen simple por 2026 (código 47)</span>
          </label>
        </fieldset>
        {result && (
          <a className={s.peek} href="#resultado">
            <strong>{VERDICTS[result.verdict]}</strong>
            <span>Ver por qué</span>
          </a>
        )}
      </form>

      <section
        id="resultado"
        className={s.result}
        data-verdict={result?.verdict}
        aria-labelledby="verdict"
      >
        <div aria-live="polite">
          <h2 id="verdict">
            {result ? VERDICTS[result.verdict] : "Tu respuesta aparece aquí"}
          </h2>
          <p className={s.why}>
            {result
              ? explain(result)
              : failed
                ? "No pudimos cargar el cálculo. Revisa tu conexión y vuelve a escribir."
                : answers
                  ? "Calculando…"
                  : "Basta con pasar uno de los cinco topes. Escribe tus cifras de 2026; unas aproximadas sirven para empezar."}
          </p>
        </div>
        {result && <Result {...result} />}
      </section>
    </div>
  );
}

function Result({ verdict, earned, deposits, sources, limits }: Filing) {
  const most = Math.max(earned, deposits);
  const parts = Object.entries(sources) as [keyof typeof sources, number][];
  const besides = deposits - sources.deposited;
  const nearestFirst = limits.toSorted(
    (a, b) =>
      Number(b.exceeded) - Number(a.exceeded) ||
      b.amount / b.limit - a.amount / a.limit,
  );
  return (
    <>
      {(verdict === "yes" || verdict === "maybe") && (
        <Link className={s.date} href="/calendario-tributario-2027">
          Mira hasta cuándo tienes plazo
        </Link>
      )}
      {deposits > 0 && (
        <div className={s.view}>
          <h3>Lo que entró y lo que ganaste</h3>
          <dl className="num">
            <div>
              <dt>Entró a tus cuentas</dt>
              <dd>{formatCop(deposits)}</dd>
            </div>
            <div className={s.bar} aria-hidden="true">
              {parts.map(([source, amount]) => (
                <span
                  key={source}
                  data-source={source}
                  style={{ inlineSize: `${(amount / most) * 100}%` }}
                />
              ))}
            </div>
            <div>
              <dt>Ganaste</dt>
              <dd>{formatCop(earned)}</dd>
            </div>
            <div className={s.bar} aria-hidden="true">
              <span
                data-source="deposited"
                style={{ inlineSize: `${(earned / most) * 100}%` }}
              />
            </div>
          </dl>
          {besides > 0 && (
            <>
              <ul className={`${s.parts} num`}>
                {parts.map(
                  ([source, amount]) =>
                    amount > 0 && (
                      <li key={source} data-source={source}>
                        {SOURCES[source]} <span>{formatCop(amount)}</span>
                      </li>
                    ),
                )}
              </ul>
              <p>
                {formatCop(besides)} entraron además de lo que ganaste. Cuentan
                para saber si declaras, aunque no todo es ingreso. Guarda los
                soportes por si la DIAN pregunta.
                {sources.others > 0 &&
                  " Si vendiste un carro o una casa, esa venta sí va en tu declaración."}
              </p>
            </>
          )}
        </div>
      )}
      <h3>Los cinco topes</h3>
      <ul className={`${s.limits} num`}>
        {nearestFirst.map(({ name, amount, limit, exceeded, source }) => (
          <li key={name} data-exceeded={exceeded}>
            <div>
              <strong>{LIMITS[name]}</strong>
              <span>
                {exceeded
                  ? "Lo pasas"
                  : formatPercent(Math.min(0.99, amount / limit))}
              </span>
            </div>
            <div className={s.bar} aria-hidden="true">
              <span
                style={{ inlineSize: `${Math.min(1, amount / limit) * 100}%` }}
              />
            </div>
            <p>
              {formatCop(amount)} de {formatCop(limit)} ·{" "}
              <a href={source.url} target="_blank" rel="noopener">
                {source.norm}
              </a>
            </p>
          </li>
        ))}
      </ul>
    </>
  );
}
