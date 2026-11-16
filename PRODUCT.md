# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Next.js (App Router), elegido por el fundador. Despliegue en Vercel con el dominio sereno.finance. Animaciones de producto en Rive (`.riv` compilado con el CLI de Rive desde RML + Luau, como en el proyecto Glemo) y video/escenas generadas con el CLI de Higgsfield. El tope de rendimiento manda: capa base liviana y capa rica solo en equipos capaces (ver `../LANDING.md`).

## Users

Independientes colombianos que son a la vez persona y negocio, con la plata mezclada en la misma cuenta (Nequi, Bancolombia, Nu, efectivo).

- **Primeros clientes:** contratistas por prestación de servicios (OPS) profesionales (salud, legal, entidades territoriales), que pagan PILA cada mes antes de poder cobrar su cuenta de cobro y temen a la UGPP y a la DIAN; y freelancers que cobran en dólares (Deel, Wise, Global66, DolarApp), confundidos con la renta mundial, la exógena y el ingreso bruto.
- **Situación al llegar:** miedo o duda puntual ("¿me toca declarar?", "¿cuánto es mi planilla?", "¿me pasé del tope?"), casi siempre desde un Android de gama media, muchas veces desde un enlace de WhatsApp, TikTok o un contador.
- Perfiles completos en `../PUBLICO.md`.

## Product Purpose

Que el independiente sepa si gana o pierde, cuánto de su plata es suya y cuánto es de la DIAN y la seguridad social, antes de que se la gaste o le llegue una carta. Éxito: usuarios con "Semanas Serenas" (mes al día y alertas atendidas), pase recomprado y ≥30% de los nuevos pagos por voz a voz.

## Positioning

El único servicio en Colombia que junta, todo el año y sin hablar con nadie: la vista de todas las cuentas y lo personal vs. el negocio, el motor DIAN/PILA determinista con recibo de cálculo, las metas protegidas y la plata encontrada con garantía. Tributi declara una vez al año; los bancos ven solo sus cuentas; los bots anotan gastos. Sereno llega a la renta con 12 meses de datos limpios.

## Operating Context

- Se usa por WhatsApp (servicio acotado a finanzas por la política de Meta) y en la web/PWA; conector para Claude y ChatGPT más adelante.
- La entrada es el medidor gratis DIAN/PILA, sin registro ni datos bancarios. El extracto (PDF o pantallazo de Nequi/Bancolombia) se pide después.
- Ritmos reales del usuario: la quincena, la planilla PILA mes vencido, la cuenta de cobro, el calendario de renta por NIT (agosto-octubre), la prima, enero (UVT y contratos nuevos).
- Pago por Nequi, Bre-B o PSE con pases prepagos.

## Capabilities and Constraints

- Ningún número lo genera un LLM: todo sale del libro mayor o del motor fiscal, con su origen visible. La IA organiza y explica; el usuario decide.
- Cero contacto: registrarse, entender, pagar, cancelar y reembolsar sin humanos; humano de respaldo solo si de verdad existe.
- Sereno no presta, no custodia plata, no presenta declaraciones con humanos propios y no es entidad vigilada por la Superfinanciera.
- **Aún no construido** (no prometer en la web hasta que funcione): medidor en producción, lectura de extractos, motor PILA/DIAN, pagos, WhatsApp verificado, recaps.
- Precios planeados: COP 39.900/mes, COP 349.000/año, Pase Fundador COP 279.000 (primeros 1.000). Garantía hasta el segundo corte de pago.

## Brand Commitments

- Nombre "sereno" en minúscula; símbolo **S de dos lunas** en ámbar de farol `#F7B538` sobre índigo noche `#0F1430`; tipografía Figtree. Archivos en `../brand/` y reglas en `../BRANDING.md`.
- Voz: tú cálido, "plata", colombianismos suaves permitidos ("tranqui", "sin enredos", "sin afán"), sin jerga fuerte, sin urgencia artificial, sin "IA" en titulares, sin exclamaciones en la voz de marca.
- Regla antiestafa visible: "Sereno nunca te pide claves, códigos ni que transfieras plata."
- Referentes elegidos por el fundador (calidad mínima exigida): Keeper (la sensación de tranquilidad), Fruitful (identidad y recorrido con scroll), Origin (hero), Monarch (cercanía y branding), Copilot (limpieza y demos animadas), YNAB, Acctual, Rocket Money; Tributi y Heru para recordar que la página debe vender. Anti-referente: Podia (ambigüedad). Detalle en `../LANDING.md`.

## Evidence on Hand

- No hay usuarios, testimonios, ratings, prensa ni aliados todavía. **No se fabrica ninguna cifra ni testimonio.**
- Sí hay: el fundador (persona real, puede firmar una nota), la marca completa, la metodología del motor (normas DIAN/UGPP citables), cuatro hechos verificables definidos en `../LANDING.md` §7.
- Personas generadas con IA solo como escenas ilustrativas con el pie "Imágenes ilustrativas", nunca como clientes.

## Product Principles

1. Claridad antes que originalidad: en 5 segundos se entiende qué es, para quién y qué gana.
2. Calma con certeza: bajar el miedo con números exactos y su fuente, nunca con urgencia.
3. No prometer lo que no está construido.
4. La página vende: un CTA principal repetido, precio claro, entrada gratis por el medidor.
5. Rápido en un Android de gama media: la experiencia rica nunca bloquea la base.

## Accessibility & Inclusion

WCAG 2.2 AA; contraste verificado de la paleta en `../BRANDING.md` §4.4; nunca color como única señal; respetar `prefers-reduced-motion`; texto base 16 px; objetivos táctiles de 48 px; lectura simple (gran parte del público tiene baja alfabetización financiera).
