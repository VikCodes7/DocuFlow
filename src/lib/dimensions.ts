import type { Dimensions, InputFormat, OutputFormat } from "../bindings";

/** Matches the backend's `Limits::max_image_pixels`. */
export const MAX_PIXELS = 100_000_000;

/** Largest width or height each format can store (backend `max_side`). */
export function maxSide(format: InputFormat | OutputFormat): number {
  switch (format) {
    case "jpeg":
      return 65_500;
    case "webp":
      return 16_383;
    case "png":
      return 2_147_483_647;
  }
}

/** A whole number of pixels typed by the user, or `null`. */
export function parsePixels(value: string): number | null {
  const trimmed = value.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const n = Number(trimmed);
  return n >= 1 && Number.isSafeInteger(n) ? n : null;
}

/** A positive percentage typed by the user, or `null`. */
export function parsePercent(value: string): number | null {
  const n = Number(value.trim().replace(",", "."));
  return Number.isFinite(n) && n > 0 ? n : null;
}

/** `side` scaled by `factor`, never below 1 px. */
const scaled = (side: number, factor: number) => Math.max(1, Math.round(side * factor));

export function scale(size: Dimensions, factor: number): Dimensions {
  return { width: scaled(size.width, factor), height: scaled(size.height, factor) };
}

/** Height that keeps `original`'s aspect ratio at `width`, and vice versa. */
export function heightFor(original: Dimensions, width: number): number {
  return scaled(original.height, width / original.width);
}
export function widthFor(original: Dimensions, height: number): number {
  return scaled(original.width, height / original.height);
}

export type SizeProblem = "tooManyPixels" | "tooLargeForFormat";

/** Why the backend would refuse this size, or `null` if it's fine. */
export function sizeProblem(size: Dimensions, format: InputFormat | OutputFormat): SizeProblem | null {
  const side = maxSide(format);
  if (size.width > side || size.height > side) return "tooLargeForFormat";
  if (size.width * size.height > MAX_PIXELS) return "tooManyPixels";
  return null;
}

/**
 * Smaller dimensions that should bring a file from `smallestBytes` down to
 * `targetBytes`. File size grows roughly with the pixel count, so the sides
 * shrink by the square root, with a margin because the estimate is rough.
 */
export function suggestSmaller(size: Dimensions, smallestBytes: number, targetBytes: number): Dimensions {
  const factor = Math.min(0.9, Math.sqrt(targetBytes / smallestBytes) * 0.9);
  return scale(size, factor);
}
