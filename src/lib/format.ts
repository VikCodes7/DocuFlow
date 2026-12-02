import type { TFunction } from "i18next";

export const KB = 1024;
export const MB = 1024 * 1024;

export type SizeUnit = "kb" | "mb";

/** Human-readable size using 1024-based units, matching the backend limits. */
export function formatBytes(t: TFunction, bytes: number, locale?: string): string {
  const number = (value: number, digits: number) =>
    new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value);
  if (bytes < KB) return t("units.bytes", { value: number(bytes, 0) });
  if (bytes < MB) return t("units.kb", { value: number(bytes / KB, bytes < 10 * KB ? 1 : 0) });
  return t("units.mb", { value: number(bytes / MB, 2) });
}

/** Converts a size typed by the user to whole bytes. `null` if it isn't a positive number. */
export function toBytes(value: string, unit: SizeUnit): number | null {
  const n = Number(value.trim().replace(",", "."));
  if (!Number.isFinite(n) || n <= 0) return null;
  const bytes = Math.floor(n * (unit === "mb" ? MB : KB));
  return bytes > 0 ? bytes : null;
}
