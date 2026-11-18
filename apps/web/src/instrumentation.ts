import { registerOTel } from "@vercel/otel";
import { otelConfig } from "./lib/otel-config";

export function register() {
  registerOTel(otelConfig({ API_ORIGIN: process.env.API_ORIGIN }));
}
