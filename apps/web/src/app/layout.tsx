import type { Metadata, Viewport } from "next";
import { Figtree } from "next/font/google";
import { SpeedInsights } from "@vercel/speed-insights/next";
import { AnalyticsLoader } from "@/components/AnalyticsLoader";
import "./globals.css";

const figtree = Figtree({
  variable: "--font-figtree",
  subsets: ["latin", "latin-ext"],
  display: "swap",
});

export const metadata: Metadata = {
  metadataBase: new URL("https://sereno.finance"),
  title: "Sereno · Tu plata, en calma",
  description:
    "Mide gratis tu planilla y qué tan cerca estás del tope para declarar, con la norma vigente. Sin registro, sin cédula ni extractos.",
  icons: {
    icon: [
      { url: "/favicon.ico", sizes: "48x48" },
      { url: "/favicon.svg", type: "image/svg+xml" },
    ],
    apple: "/apple-touch-icon.png",
  },
  manifest: "/site.webmanifest",
  openGraph: {
    title: "Sereno · Tu plata, en calma",
    description:
      "Cuánto es tuyo y cuánto es de la DIAN. Mide gratis tu planilla y el tope para declarar.",
    locale: "es_CO",
    type: "website",
  },
};

export const viewport: Viewport = {
  themeColor: "#2f5aa0",
};

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html lang="es-CO" className={figtree.variable} suppressHydrationWarning>
      <body>
        {/* Before first paint: on capable devices the HTML cards wait for Rive. */}
        <script
          dangerouslySetInnerHTML={{
            __html: `try{var m=matchMedia,n=navigator,c=n.connection||{};if(!m('(prefers-reduced-motion: reduce)').matches&&!m('(max-width: 900px)').matches&&!c.saveData&&(n.hardwareConcurrency||4)>=4&&(n.deviceMemory||4)>=4)document.documentElement.classList.add('rive-pending')}catch(e){}`,
          }}
        />
        {children}
        <AnalyticsLoader />
        <SpeedInsights />
      </body>
    </html>
  );
}
