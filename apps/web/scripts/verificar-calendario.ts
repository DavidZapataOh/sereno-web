// Compara el cálculo de plazos con el calendario 2026 publicado por la DIAN (Calendario_Tributario_2026.pdf)
// y muestra las fechas 2027. Uso: npx tsx scripts/verificar-calendario.ts
import { plazosRenta } from "../src/lib/calendario";

const dian2026 = [
  12, 13, 14, 18, 19, 20, 21, 24, 25, 26, 27, 28, 31, 1, 2, 3, 4, 7, 8, 9, 10,
  11, 14, 15, 16, 17, 18, 21, 22, 23, 24, 25, 28, 1, 2, 5, 6, 7, 8, 9, 13, 14,
  15, 16, 19, 20, 21, 22, 23, 26,
];
const p26 = plazosRenta(2026);
const malos = p26.flatMap((p, i) =>
  p.fecha.getUTCDate() === dian2026[i]
    ? []
    : [
        `${p.desde}-${p.hasta}: cálculo ${p.fecha.getUTCDate()} / DIAN ${dian2026[i]}`,
      ],
);
console.log(
  malos.length ? malos : "2026 coincide con la DIAN en las 50 fechas",
);
console.log(
  plazosRenta(2027)
    .map((p) => `${p.desde}-${p.hasta} ${p.fecha.toISOString().slice(5, 10)}`)
    .join(" | "),
);
