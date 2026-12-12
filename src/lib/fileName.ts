// Mirrors the backend's `pdf_file_name` checks so problems show while typing.
// The backend checks again and is the authority.

export const MAX_NAME_CHARS = 200;

export type NameProblem = "empty" | "invalidChars" | "reserved" | "tooLong";

/** Name without a trailing `.pdf`, trailing dots or spaces (Windows drops them). */
export function baseName(typed: string): string {
  let base = typed.trim();
  if (base.toLowerCase().endsWith(".pdf")) base = base.slice(0, -4);
  return base.replace(/[. ]+$/, "");
}

export function nameProblem(typed: string): NameProblem | null {
  const base = baseName(typed);
  if (!base) return "empty";
  // eslint-disable-next-line no-control-regex
  if (/[/\\:*?"<>|\u0000-\u001f\u007f]/.test(base)) return "invalidChars";
  if ([...base].length > MAX_NAME_CHARS) return "tooLong";
  const device = (base.split(".")[0] ?? "").toUpperCase();
  if (/^(CON|PRN|AUX|NUL|COM\d|LPT\d)$/.test(device)) return "reserved";
  return null;
}

/** File name without its extension: `IMG_0001.JPG` → `IMG_0001`. */
export function stem(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}
