import type { Metadata } from "next";
import { Nav } from "@/components/Nav";
import { Footer } from "@/components/Footer";
import { PRIVACY_NOTICE_VERSION } from "@/lib/db";
import s from "./privacy.module.css";

export const metadata: Metadata = {
  title: "Cómo cuidamos tus datos · Sereno",
  description: "Aviso de privacidad de Sereno (Ley 1581 de 2012).",
};

export default function PrivacyPage() {
  return (
    <>
      <Nav tone="light" className={s.nav} />
      <main className={s.main}>
        <article className={s.doc}>
          <h1>Cómo cuidamos tus datos</h1>
          <p className={s.meta}>
            Aviso de privacidad · versión {PRIVACY_NOTICE_VERSION}
          </p>

          <h2>Quién es responsable</h2>
          <p>
            Sereno es una marca de <strong>GLEMO S.A.S.</strong>, NIT
            902.091.972-5, con domicilio en Medellín, Colombia. GLEMO S.A.S. es
            la responsable de los datos que nos dejas en esta página. Para
            cualquier consulta, corrección o para pedir que borremos tus datos,
            escribe a{" "}
            <a href="mailto:datos@sereno.finance">datos@sereno.finance</a>.
          </p>

          <h2>Qué datos guardamos y para qué</h2>
          <ul>
            <li>
              <strong>Tu celular</strong>, solo si lo dejas en «Avísame por
              WhatsApp», junto con la fecha y la versión de este aviso que
              aceptaste. Lo usamos para escribirte una sola vez cuando Sereno
              abra.
            </li>
            <li>
              <strong>Recordatorio de tu fecha de renta</strong>, solo si lo
              pides en el calendario tributario: guardamos tu celular y los dos
              últimos dígitos de tu NIT (nunca el número completo) para
              escribirte antes de tu fecha y cuando Sereno abra.
            </li>
            <li>
              <strong>
                El medidor y «¿Me toca declarar?» no guardan nada:
              </strong>{" "}
              el cálculo de tu planilla y de los topes pasa en tu navegador. No
              pedimos cédula, nombre ni extractos.
            </li>
            <li>
              <strong>Cómo se usa la página</strong>, para mejorarla: desde
              dónde llegas (por ejemplo, un enlace de Instagram), qué secciones
              ves, en qué haces clic, tu tipo de dispositivo y grabaciones
              anónimas de la navegación. En esas grabaciones lo que escribes y
              los resultados de esos cálculos aparecen tapados. No usamos
              cookies ni píxeles de publicidad. Si dejas tu número, guardamos
              con él de dónde llegaste.
            </li>
            <li>
              <strong>Los errores de la página</strong>, para arreglarlos: si
              algo falla, nos llega qué falló, en qué página y desde qué tipo de
              navegador. Antes de enviarlo tapamos números y correos, y no
              guardamos tu dirección IP con el error.
            </li>
          </ul>

          <h2>Lo que no hacemos</h2>
          <ul>
            <li>
              No vendemos ni compartimos tus datos con terceros para publicidad
              o créditos.
            </li>
            <li>
              Tus datos de Sereno se usan solo en Sereno. No se usan ni se
              comparten con los demás productos de GLEMO S.A.S.
            </li>
            <li>
              No te pedimos claves, códigos ni que transfieras plata. Si alguien
              lo hace a nombre de Sereno, es una estafa.
            </li>
          </ul>

          <h2>Tus derechos</h2>
          <p>
            Según la Ley 1581 de 2012 puedes conocer, actualizar, rectificar y
            pedir que borremos tus datos, y revocar tu autorización cuando
            quieras. Escríbenos a{" "}
            <a href="mailto:datos@sereno.finance">datos@sereno.finance</a> y
            respondemos dentro de los plazos de ley. También puedes acudir a la
            Superintendencia de Industria y Comercio.
          </p>

          <h2>Dónde se guardan</h2>
          <p>
            Tu número, en una base de datos cifrada de un proveedor de nube
            (Neon, en Estados Unidos). La medición de uso de la página, en
            PostHog (Estados Unidos). Los errores de la página, en Sentry
            (Estados Unidos). Al usar la página y dejar tu número aceptas esa
            transferencia, que se hace solo para los fines descritos.
          </p>
        </article>
      </main>
      <Footer />
    </>
  );
}
