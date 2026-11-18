import { registerOTel } from "@vercel/otel";
import { otelConfig } from "./lib/otel-config";

export function register() {
  registerOTel(otelConfig(process.env));
}
