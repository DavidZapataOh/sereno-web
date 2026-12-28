import { packages } from "@/lib/server-engine";
import { publish } from "@/lib/tax-rules";

export const dynamic = "force-static";
export const dynamicParams = false;

const PUBLISHED = publish(packages());

export const generateStaticParams = () =>
  PUBLISHED.map(({ file }) => ({ file }));

export async function GET(
  _: Request,
  { params }: { params: Promise<{ file: string }> },
) {
  const { file } = await params;
  const found = PUBLISHED.find((one) => one.file === file);
  if (!found) return new Response(null, { status: 404 });
  return new Response(found.text, {
    headers: { "Content-Type": "application/json; charset=utf-8" },
  });
}
