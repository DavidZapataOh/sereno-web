---
name: Sereno
description: Tu plata, en calma. Cielo andino en hora azul, cifras exactas con su fuente.
colors:
  lantern-400: "#F7B538"
  lantern-300: "#FFD27A"
  lantern-600: "#D9921A"
  night-950: "#0A0E24"
  night-900: "#0F1430"
  night-700: "#222A5A"
  ink-2: "#3A4170"
  ink-3: "#5A6190"
  periwinkle-100: "#E4E8F7"
  mist-50: "#F6F7FB"
  mist-300: "#C9CCDD"
  mist-500: "#9095B3"
  white: "#FFFFFF"
  blue-hour: "#2F5AA0"
  sky: "#5BB8F0"
  water: "#3FCFA6"
  rose: "#E58BC0"
  card-glass: "rgba(240, 243, 253, 0.86)"
  card-solid: "rgba(255, 255, 255, 0.92)"
  chip-veil: "rgba(255, 255, 255, 0.85)"
typography:
  display:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "calc(min(100vw, 1920px) / 1536 * 110)"
    fontWeight: 700
    lineHeight: 0.955
    letterSpacing: "-0.032em"
  display-mobile:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "clamp(3.1rem, 15vw, 5.5rem)"
    fontWeight: 700
    lineHeight: 0.955
    letterSpacing: "-0.032em"
  headline:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "clamp(2rem, 3.6vw, 3.5rem)"
    fontWeight: 600
    lineHeight: 1.08
    letterSpacing: "-0.022em"
  figure-xl:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "clamp(2.6rem, 5.4vw, 5rem)"
    fontWeight: 700
    lineHeight: 1
    letterSpacing: "-0.035em"
    fontFeature: '"tnum"'
  figure:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "clamp(1.8rem, 2.8vw, 2.6rem)"
    fontWeight: 700
    lineHeight: 1.1
    letterSpacing: "-0.025em"
    fontFeature: '"tnum"'
  title:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "clamp(1.3rem, 1.7vw, 1.6rem)"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "-0.012em"
  lede:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "clamp(1.05rem, 1.35vw, 1.3rem)"
    fontWeight: 400
    lineHeight: 1.6
  body:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "1.0625rem"
    fontWeight: 400
    lineHeight: 1.55
    fontFeature: '"ss01"'
  button:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "1.125rem"
    fontWeight: 600
    lineHeight: 1
  label:
    fontFamily: "Figtree, system-ui, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 500
    lineHeight: 1
rounded:
  field-sm: "14px"
  field: "18px"
  item: "20px"
  card: "22px"
  price: "24px"
  surface: "28px"
  panel: "32px"
  device: "44px"
  band: "clamp(32px, 4.2vw, 64px)"
  pill: "999px"
spacing:
  gutter: "clamp(1.25rem, 6.7vw, 6.5rem)"
  section-y: "clamp(80px, 9vw, 150px)"
  night-y: "clamp(90px, 10vw, 160px)"
  block-gap: "clamp(48px, 5vw, 80px)"
  column-gap: "clamp(40px, 6vw, 110px)"
  chip-gap: "10px"
  stack-gap: "18px"
  content-max: "1320px"
components:
  button-primary:
    backgroundColor: "{colors.lantern-400}"
    textColor: "{colors.night-900}"
    typography: "{typography.button}"
    rounded: "{rounded.pill}"
    padding: "0 32px"
    height: "56px"
  button-primary-hover:
    backgroundColor: "{colors.lantern-300}"
    textColor: "{colors.night-900}"
  button-secondary-on-night:
    backgroundColor: "{colors.white}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.field-sm}"
    padding: "0 22px"
    height: "52px"
  chip-ejemplo:
    backgroundColor: "{colors.chip-veil}"
    textColor: "{colors.ink-2}"
    typography: "{typography.label}"
    rounded: "{rounded.pill}"
    padding: "7px 12px"
  card-glass:
    backgroundColor: "{colors.card-glass}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.card}"
    padding: "26px 28px"
  card-surface:
    backgroundColor: "{colors.white}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.surface}"
    padding: "clamp(26px, 3vw, 44px)"
  split-panel:
    backgroundColor: "{colors.card-solid}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.panel}"
    padding: "clamp(28px, 3.2vw, 52px)"
  tab:
    backgroundColor: "{colors.mist-50}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.pill}"
    padding: "0 20px"
    height: "48px"
  tab-selected:
    backgroundColor: "{colors.night-900}"
    textColor: "{colors.white}"
  question-chip:
    backgroundColor: "{colors.white}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.pill}"
    padding: "0 18px"
    height: "46px"
  question-chip-pressed:
    backgroundColor: "{colors.lantern-300}"
    textColor: "{colors.night-900}"
  input-amount:
    backgroundColor: "{colors.mist-50}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.field}"
    padding: "0 20px"
    height: "68px"
  faq-item:
    backgroundColor: "{colors.white}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.item}"
    padding: "16px 24px"
  price-card:
    backgroundColor: "{colors.white}"
    textColor: "{colors.night-900}"
    rounded: "{rounded.price}"
    padding: "28px"
  price-card-featured:
    backgroundColor: "{colors.night-900}"
    textColor: "{colors.white}"
    rounded: "{rounded.price}"
    padding: "28px"
  phone-mock:
    backgroundColor: "{colors.night-950}"
    textColor: "{colors.white}"
    rounded: "{rounded.device}"
    padding: "14px"
---

# Design System: Sereno

## Overview

**Creative North Star: "El cielo que se aclara"**

Sereno se ve como un cielo andino en hora azul: fotografía cinematográfica a sangre (cobalto que baja a rosa y ámbar en el horizonte, mar de nubes, palmas de cera, un pueblo con luces) y, flotando encima, el producto respondiendo en tarjetas nítidas. La página abre luminosa, baja a superficies de lectura periwinkle y niebla con texto índigo, y cierra de noche, con el farol encendido. La calma no viene de la decoración. La da que cada cifra sea exacta, tabular y con su fuente a la vista.

La densidad es baja y respirada: secciones con mucho aire vertical, una idea por banda, un solo acento ámbar que marca la acción. El índigo noche hace de tinta y nunca hay grises neutros; hasta el texto secundario es índigo. El movimiento exhala: entra rápido y se asienta despacio, y toda animación es una mejora sobre una página que ya está completa sin ella.

El mundo rechaza explícitamente el hero oscuro de fintech y el muro de tarjetas con íconos (contrato de dirección de `/`). La noche existe, pero como cierre y como banda de franqueza, no como portada.

**Key Characteristics:**

- Fotografía de hora azul a sangre arriba; fotografía de noche como cierre.
- Superficies de lectura periwinkle (`periwinkle-100`) y niebla (`mist-50`), texto índigo noche.
- Un único acento: ámbar de farol, en pastillas de acción y en la S de dos lunas.
- Tarjetas de producto blancas o translúcidas que flotan, cada una con su chip "Ejemplo".
- Órbita punteada fina que une los momentos del producto.
- Figtree con cifras tabulares; montos en peso 700 con tracking negativo.
- Curva "exhalar" en todo; el reparto del pago guiado por scroll como interacción insignia.

## Colors

Cielo luminoso arriba, lectura fría y clara en el medio, noche índigo abajo, y un solo farol ámbar que atraviesa todo.

Los tokens van en inglés y equivalen a los nombres de marca de BRANDING: `lantern` = farol, `mist` = niebla, `night` = noche, `periwinkle` = peri, `blue-hour` = hora azul.

### Primary

- **Ámbar de farol** (`lantern-400`): el único acento. Rellena las pastillas de acción ("Calcular mi planilla gratis"), la S del logo, el anillo de foco, el subrayado de los enlaces de acción y el borde de la regla antiestafa. Sobre fondo claro es siempre relleno con texto `night-900` encima, nunca color de letra.
- **Farol encendido** (`lantern-300`): estado hover del botón ámbar, chip de pregunta presionado, selección de texto, y texto cálido sobre noche (firma del fundador, promesa del footer).
- **Farol hondo** (`lantern-600`): solo el caret del campo de monto. Ver el defecto anotado al final sobre su uso en los números de paso.

### Secondary

- **Hora azul** (`blue-hour`): el color de respaldo del cielo mientras carga la fotografía y el `theme-color` del navegador. Nunca superficie de lectura.

### Tertiary (colores de concepto, solo en datos)

- **Cielo** (`sky`): segmento "Planilla" del reparto del pago; luz fría en el gradiente del medidor (16%).
- **Rosa** (`rose`): segmento "Para la DIAN" del reparto.
- **Agua** (`water`): barra de avance hacia el tope DIAN, viñetas de "Lo que Sereno hace", confirmación de aviso (16% de relleno, 50% de borde).
- El segmento "Meta" usa `lantern-400`; el segmento "Tuya, para vivir" usa un periwinkle pálido sobre blanco.

### Neutral

- **Índigo noche** (`night-900`): la tinta de toda la página clara; fondo de la banda "De frente", del precio destacado y de la pestaña seleccionada.
- **Noche profunda** (`night-950`): footer y el teléfono de la conversación.
- **Noche media** (`night-700`): burbuja de Sereno en el chat y avatar.
- **Índigo secundario** (`ink-2`): texto secundario, chips, leyendas. Índigo, nunca gris.
- **Índigo tenue** (`ink-3`): notas, fuentes, pies de figura, ayuda de campos.
- **Periwinkle** (`periwinkle-100`): superficie de lectura principal: la banda que asoma bajo el hero, los pasos y las preguntas.
- **Niebla** (`mist-50`): fondo del cuerpo, campos y pestañas en reposo.
- **Niebla de noche** (`mist-300`): texto secundario sobre noche y la barra de scroll.
- **Niebla gris** (`mist-500`): placeholder del campo y viñetas de "Lo que Sereno no hace".
- **Blanco**: tarjetas de producto, texto sobre fotografía y sobre noche.

### Named Rules

**The Farol Único Rule.** Hay un solo color de acento y es el ámbar de farol. Marca la acción y la firma; no decora. Sobre fondo claro nunca es color de letra (contraste insuficiente, BRANDING §4.5).

**The Índigo, Nunca Gris Rule.** El texto secundario sobre superficies claras es `ink-2` o `ink-3`, índigos. Ningún gris neutro entra en la página clara.

**The Concepto Es Dato Rule.** Cielo, rosa y agua solo pintan partes de la plata (segmentos, barras, viñetas de estado). Nunca son fondo de sección, ilustración ni decoración.

## Typography

**Display Font:** Figtree (con system-ui, sans-serif)
**Body Font:** Figtree (con system-ui, sans-serif)

**Character:** Una sola familia geométrica y amable, que pasa de un titular blanco enorme y apretado sobre el cielo a montos tabulares densos dentro de las tarjetas. El cuerpo activa `ss01`; toda cifra activa `tnum`.

### Hierarchy

- **Display** (700, ~110px a 1536 de ancho escalado con la unidad del comp; en móvil `clamp(3.1rem, 15vw, 5.5rem)`; 0.955): solo el H1 del hero, blanco, en dos líneas, con una sombra de texto azul muy difusa para leer sobre la foto.
- **Headline** (600, `clamp(2rem, 3.6vw, 3.5rem)`, 1.08): titulares de sección; centrados con máximo 22ch, o alineados a la izquierda en las columnas dobles.
- **Figure XL / Figure** (700, tracking -0.035em / -0.025em, tabulares): el total del reparto, la planilla del medidor, los montos de las tarjetas y los precios.
- **Title** (600, `clamp(1.3rem, 1.7vw, 1.6rem)`, 1.2): títulos de paso y de tarjeta.
- **Lede** (400, `clamp(1.05rem, 1.35vw, 1.3rem)`, 1.6): entradillas centradas, máximo 62ch, en `ink-2`.
- **Body** (400, 1.0625rem, 1.55): texto corrido; columnas de 42ch en las secciones dobles, 64ch en respuestas.
- **Label** (500, 0.8125rem, 1): chips "Ejemplo", notas pequeñas y fuentes.

### Named Rules

**The Cifra Tabular Rule.** Todo monto, porcentaje o UVT lleva la clase `.num` (`tnum`). Una cifra con dígitos proporcionales es un error.

**The Titular Inmediato Rule.** El H1 pinta en el primer frame; nunca se anima. Solo lo que viene después se asienta.

## Layout

El hero se mide contra el comp aprobado de 1536 × 1024 con una unidad propia (`--u = min(100vw, 1920px) / 1536`): a la izquierda la copia en ~670u, a la derecha tres tarjetas en escalera sobre la órbita. Bajo 900px la unidad vuelve a 1px, la órbita desaparece y las tarjetas se apilan con sangrías escalonadas (0, 8%, 16%).

Debajo, cada sección usa el gutter fluido (`spacing.gutter`) y un padding vertical de `spacing.section-y`; el contenido se limita a 1320px (columnas dobles 5fr / 6fr) o 1240px (pasos, precios). La columna de texto de "Así te contesta Sereno" es sticky a 120px. Puntos de quiebre: 900px (todo a una columna, nav sin enlaces, pasos verticales) y 560px (precios y leyenda del reparto a una columna, formulario de aviso en bloque). Objetivos táctiles de 44 a 56px.

Ritmo de la página: hero fotográfico → banda periwinkle que asoma → niebla → periwinkle → niebla → gradiente niebla-a-periwinkle del medidor → noche "De frente" → niebla del precio → periwinkle de preguntas → cierre fotográfico de noche → footer noche profunda.

**The Banda Que Asoma Rule.** La transición del cielo a la lectura es una banda periwinkle con esquinas superiores redondeadas (`rounded.band`) que sube sobre la fotografía (-142u en escritorio, -64px en móvil) y deja ver su titular desde el primer viewport.

## Elevation & Depth

Sistema híbrido: las superficies de sección son planas y se separan por tono (niebla, periwinkle, noche). La profundidad es de las tarjetas de producto, que flotan con sombras largas, difusas y teñidas de índigo noche, nunca negras. Las tarjetas sobre la foto suman vidrio: desenfoque de 16px con saturación 1.25 y un filo blanco interior.

### Shadow Vocabulary

- **Tarjeta** (`0 1px 2px rgb(15 20 48 / 0.06), 0 18px 40px -14px rgb(15 20 48 / 0.28)`): reparto del pago y medidor.
- **Suave** (`0 1px 2px rgb(15 20 48 / 0.05), 0 10px 28px -12px rgb(15 20 48 / 0.18)`): perfiles, números de paso, pregunta abierta.
- **Vidrio en órbita** (`0 1px 0 rgb(255 255 255 / 0.9) inset, 0 2px 4px rgb(15 20 48 / 0.06), 0 26px 50px -18px rgb(15 20 48 / 0.42)`): las tres tarjetas del hero.
- **Resplandor de farol** (`0 1px 0 rgb(255 255 255 / 0.45) inset, 0 10px 26px -10px rgb(122 70 0 / 0.55)`): pastillas ámbar; en hover sube a `0 16px 32px -12px`.
- **Teléfono** (`0 40px 80px -30px rgb(15 20 48 / 0.55)`) y **precio destacado** (`0 30px 60px -28px rgb(15 20 48 / 0.6)`).

### Named Rules

**The Sombra Marina Rule.** Toda sombra está teñida de `night-900` (o de ámbar quemado bajo el botón). Ninguna sombra es negra pura ni dura.

## Shapes

Formas redondas y suaves: pastillas completas para toda acción, chip y pestaña; tarjetas entre 20 y 32px según su tamaño; el teléfono a 44px. Las bandas de sección no tienen esquinas, salvo la banda que asoma. Los números de paso son círculos blancos de 64px.

La línea punteada es el motivo propio: una elipse blanca punteada (trazo 1.6, guion 5/7) une las tarjetas del hero y deriva lentamente; la misma idea reaparece como un camino discontinuo índigo al 18% entre los tres pasos, horizontal en escritorio y vertical en móvil.

**The Órbita Rule.** Los momentos del producto se unen con una línea punteada fina; nunca con flechas, conectores sólidos ni ilustración.

## Components

### Buttons

- **Shape:** pastilla completa (`rounded.pill`).
- **Primary:** relleno `lantern-400`, texto `night-900` en 600, alto 56px (67u en el hero, 58u en la nav), con el resplandor de farol.
- **Hover / Focus:** pasa a `lantern-300`, sube 1px y el resplandor crece; al presionar vuelve a 0. Foco global: anillo de 3px `lantern-400` con 3px de separación.
- **Enlace de acción:** texto subrayado de 2px (blanco sobre la foto; subrayado ámbar con texto índigo sobre claro), con flecha que avanza 3px en hover.
- **Secundario sobre noche:** botón blanco con texto `night-900`, radio 14px, en el formulario de aviso.

### Chips

- **"Ejemplo":** pastilla blanca al 85% (75% sobre el vidrio), borde índigo al 8%, texto `ink-2` 500. Acompaña toda cifra que no viene del usuario.
- **Pregunta:** pastilla blanca de 46px con borde índigo al 14%; presionada pasa a `lantern-300` con borde `lantern-400` y se encoge a 0.96 durante 160ms.
- **Garantías sobre la foto** (/medidor): blanco al 16% con desenfoque de 10px y borde blanco al 35%.

### Cards / Containers

- **Vidrio en órbita (hero):** `card-glass`, radio 22, filo blanco al 75%, desenfoque, chip "Ejemplo" en la cabecera, monto grande con desglose en una línea separada por un filete índigo al 12%.
- **Superficie de producto:** blanco, radio 28, borde índigo al 5%, sombra Tarjeta o Suave (medidor, perfiles).
- **Precio:** blanco, radio 24, borde índigo al 8%; la opción anual se invierte a `night-900`.
- **Regla antiestafa:** sobre noche, blanco al 6%, borde ámbar al 40%, radio 22, la S de dos lunas a 44px.

### Inputs / Fields

- **Monto:** campo de 68px, fondo `mist-50`, borde índigo al 16% de 1.5px, radio 18, signo `$` y cifra en 600 tabular.
- **Focus:** el borde pasa a `night-900` con un halo ámbar de 4px al 35%; caret `lantern-600`.
- **Sobre noche (aviso):** fondo blanco al 8%, borde blanco al 25%, foco con borde `lantern-400`; prefijo +57 en bloque aparte.

### Navigation

- **Nav del hero:** logo blanco con S ámbar, tres enlaces blancos en 500 al 94% que se subrayan en hover, pastilla ámbar a la derecha. En móvil se ocultan los enlaces y queda logo + pastilla de 44px.
- **Pestañas de perfil:** pastillas de 48px en `mist-50`; la seleccionada se invierte a `night-900` con texto blanco; flechas del teclado para moverse.

### El reparto del pago (Signature Component)

Una tarjeta blanca al 92% (radio 32) con "Te pagaron", el total en Figure XL y una barra de cuatro segmentos proporcionales: tuya (periwinkle), planilla (`sky`), DIAN (`rose`), meta (`lantern-400`), con leyenda en tabulares y un pie con la fuente. Al entrar en pantalla la barra llega entera, desaturada y sin separación, y se reparte con el scroll: los huecos crecen de 0 a 6px y cada segmento toma su color y su radio de 16px (`animation-timeline: view()`, rango `entry 30% cover 45%`, sin JavaScript). Sin soporte o con movimiento reducido, se ve repartida desde el principio.

### Conversación

Un teléfono `night-950` con burbujas: las del usuario blancas, las de Sereno en `night-700` con borde ámbar al 35%. Las respuestas aparecen tras tres puntos que laten al ver la sección; con movimiento reducido aparecen completas.

### Motion

Curva "exhalar" `cubic-bezier(0.16, 1, 0.3, 1)` a 320ms para todo cambio de estado. En el hero, subtítulo, acciones y tarjetas se asientan en 900ms (de 12px abajo y 6px de desenfoque) con escalonado de 70 a 420ms; la órbita se dibuja en 1.8s y deriva en un ciclo de 60s. Todo vive dentro de `prefers-reduced-motion: no-preference`, y el scroll suave se apaga con movimiento reducido.

**The Mejora Progresiva Rule.** El estado estático es el estado final. Ninguna información depende de que una animación corra; la animación solo cuenta cómo se llegó ahí.

**The Ejemplo Rule.** Toda cifra mostrada sin datos del usuario sale de `lib/tax-rules.ts` (nunca escrita a mano) y lleva el chip "Ejemplo". No hay testimonios, ratings, logos de prensa ni contadores de usuarios: no existen, y no se fabrican.

## Do's and Don'ts

### Do:

- **Do** abrir con fotografía de hora azul a sangre y texto blanco; cerrar con la fotografía de noche y el farol.
- **Do** leer sobre `periwinkle-100` y `mist-50` con tinta `night-900`, y secundarios en `ink-2` / `ink-3`.
- **Do** usar el ámbar `lantern-400` como relleno de la acción principal con texto `night-900`, y repetir esa misma pastilla en cada punto de decisión.
- **Do** poner chip "Ejemplo" a toda cifra que no venga del usuario y mostrar la fuente de la norma (UVT, tope, tarifas) junto al cálculo.
- **Do** marcar toda cifra con `.num` (tabulares) y escribir pesos colombianos con punto de miles (`$4.800.000`).
- **Do** unir los momentos del producto con la órbita o el camino punteado.
- **Do** animar con la curva exhalar y dejar el H1 quieto; envolver todo movimiento en `prefers-reduced-motion: no-preference`.
- **Do** teñir las sombras de índigo noche y hacerlas largas y difusas.

### Don't:

- **Don't** hacer un hero oscuro de fintech ni un muro de tarjetas con íconos.
- **Don't** usar el ámbar como color de letra sobre fondo claro.
- **Don't** introducir un segundo color de acento ni usar cielo, rosa o agua como decoración.
- **Don't** usar grises neutros para texto ni sombras negras.
- **Don't** fabricar testimonios, ratings, cifras de usuarios, logos de prensa ni capturas de un producto que no existe.
- **Don't** usar fotos de stock de personas, billetes, monedas, escudos ni flechas hacia arriba (BRANDING).
- **Don't** hacer que el contenido dependa de una animación: sin soporte de `animation-timeline` o con movimiento reducido, la página debe estar completa.
