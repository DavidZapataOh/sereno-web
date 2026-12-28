const KEY = "sereno_meter_income";

/**
 * Hands the income typed on the home page to the full meter. It stays in the tab: in the address it
 * would reach the server's logs and analytics.
 */
export function keepIncome(income: number) {
  try {
    sessionStorage.setItem(KEY, String(income));
  } catch {}
}

/** What the home page handed over, or the example of a public link such as /medidor?ingreso=6000000. */
export function takeIncome(): number {
  let income: string | null = null;
  try {
    income = sessionStorage.getItem(KEY);
    sessionStorage.removeItem(KEY);
  } catch {}
  income ??= new URLSearchParams(location.search).get("ingreso");
  return /^[0-9]{1,10}$/.test(income ?? "") ? Number(income) : 0;
}
