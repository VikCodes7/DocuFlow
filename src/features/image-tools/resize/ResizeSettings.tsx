import { useId } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../../components/Button";
import { heightFor, maxSide, parsePixels, sizeProblem, widthFor } from "../../../lib/dimensions";
import type { ImageDetails } from "../../../services/images";
import { OutputFolder } from "../shared/ImageViews";
import { originalSize, PERCENT_PRESETS, type ResizeMode, type Settings, targetSize } from "./useResizeImage";

const MODES: ResizeMode[] = ["percent", "pixels"];

const inputClass =
  "w-28 rounded-md border border-neutral-300 bg-white px-3 py-1.5 tabular-nums aria-[invalid=true]:border-red-500 dark:border-neutral-600 dark:bg-neutral-900";

export function ResizeSettings({
  details,
  settings,
  disabled,
  onChange,
  onChooseFolder,
  onSubmit,
}: {
  details: ImageDetails;
  settings: Settings;
  disabled: boolean;
  onChange: (settings: Partial<Settings>) => void;
  onChooseFolder: () => void;
  onSubmit: () => void;
}) {
  const { t } = useTranslation();
  const ids = { percent: useId(), width: useId(), height: useId(), status: useId() };
  const original = originalSize(details);
  const format = details.info.format;
  const size = targetSize(details, settings);
  const problem = size ? sizeProblem(size, format) : null;
  const canSubmit = size !== null && problem === null && !disabled;

  // With the aspect ratio locked, typing one side fills in the other.
  const setWidth = (width: string) => {
    const w = parsePixels(width);
    onChange(settings.keepAspect && w !== null ? { width, height: String(heightFor(original, w)) } : { width });
  };
  const setHeight = (height: string) => {
    const h = parsePixels(height);
    onChange(settings.keepAspect && h !== null ? { height, width: String(widthFor(original, h)) } : { height });
  };
  const setKeepAspect = (keepAspect: boolean) => {
    const w = parsePixels(settings.width);
    onChange(keepAspect && w !== null ? { keepAspect, height: String(heightFor(original, w)) } : { keepAspect });
  };

  let status: string;
  if (!size) status = t(settings.mode === "percent" ? "resize.invalid.percent" : "resize.invalid.pixels");
  else if (problem === "tooLargeForFormat")
    status = t("resize.problem.tooLargeForFormat", {
      format: t(`formats.${format}`),
      max: new Intl.NumberFormat().format(maxSide(format)),
    });
  else if (problem === "tooManyPixels") status = t("resize.problem.tooManyPixels");
  else if (size.width === original.width && size.height === original.height) status = t("resize.sameSize");
  else if (size.width > original.width || size.height > original.height) status = t("resize.enlarging");
  else status = t("resize.help", { format: t(`formats.${format}`) });
  const isWarning = !size || problem !== null;

  return (
    <form
      className="space-y-6 rounded-xl border border-neutral-200 bg-white p-5 dark:border-neutral-800 dark:bg-neutral-950"
      onSubmit={(e) => {
        e.preventDefault();
        if (canSubmit) onSubmit();
      }}
    >
      <fieldset disabled={disabled} className="space-y-6">
        <fieldset>
          <legend className="text-sm font-medium">{t("resize.mode.label")}</legend>
          <div className="mt-2 inline-flex rounded-lg border border-neutral-300 p-0.5 dark:border-neutral-700">
            {MODES.map((mode) => (
              <label
                key={mode}
                className="cursor-pointer rounded-md px-3 py-1 text-sm has-checked:bg-blue-600 has-checked:text-white has-focus-visible:outline-2 has-focus-visible:outline-blue-600"
              >
                <input
                  type="radio"
                  name="resize-mode"
                  value={mode}
                  checked={settings.mode === mode}
                  onChange={() => onChange({ mode })}
                  className="sr-only"
                />
                {t(`resize.mode.${mode}`)}
              </label>
            ))}
          </div>
        </fieldset>

        {settings.mode === "percent" ? (
          <div>
            <label htmlFor={ids.percent} className="block text-sm font-medium">
              {t("resize.percent")}
            </label>
            <div className="mt-2 flex items-center gap-2">
              <input
                id={ids.percent}
                inputMode="decimal"
                value={settings.percent}
                onChange={(e) => onChange({ percent: e.target.value })}
                aria-invalid={!size}
                aria-describedby={ids.status}
                className={inputClass}
              />
              <span aria-hidden="true">%</span>
            </div>
            <div className="mt-2 flex flex-wrap gap-2" role="group" aria-label={t("resize.percentPresets")}>
              {PERCENT_PRESETS.map((p) => (
                <button
                  key={p}
                  type="button"
                  aria-pressed={settings.percent.trim() === String(p)}
                  onClick={() => onChange({ percent: String(p) })}
                  className="rounded-full border border-neutral-300 px-3 py-0.5 text-xs hover:bg-neutral-100 aria-pressed:border-blue-600 aria-pressed:bg-blue-50 aria-pressed:text-blue-700 dark:border-neutral-600 dark:hover:bg-neutral-800 dark:aria-pressed:bg-blue-950 dark:aria-pressed:text-blue-200"
                >
                  {p}%
                </button>
              ))}
            </div>
          </div>
        ) : (
          <div>
            <div className="flex flex-wrap items-end gap-3">
              <div>
                <label htmlFor={ids.width} className="block text-sm font-medium">
                  {t("resize.width")}
                </label>
                <input
                  id={ids.width}
                  inputMode="numeric"
                  value={settings.width}
                  onChange={(e) => setWidth(e.target.value)}
                  aria-invalid={parsePixels(settings.width) === null}
                  aria-describedby={ids.status}
                  className={`mt-2 ${inputClass}`}
                />
              </div>
              <span className="pb-2" aria-hidden="true">
                ×
              </span>
              <div>
                <label htmlFor={ids.height} className="block text-sm font-medium">
                  {t("resize.height")}
                </label>
                <input
                  id={ids.height}
                  inputMode="numeric"
                  value={settings.height}
                  onChange={(e) => setHeight(e.target.value)}
                  aria-invalid={parsePixels(settings.height) === null}
                  aria-describedby={ids.status}
                  className={`mt-2 ${inputClass}`}
                />
              </div>
              <span className="pb-2 text-sm text-neutral-600 dark:text-neutral-400">{t("resize.pixelsUnit")}</span>
            </div>
            <label className="mt-3 flex items-center gap-2 text-sm">
              <input type="checkbox" checked={settings.keepAspect} onChange={(e) => setKeepAspect(e.target.checked)} />
              {t("resize.keepAspect")}
            </label>
          </div>
        )}

        <div id={ids.status} aria-live="polite">
          {size && (
            <p className="text-sm font-medium tabular-nums">
              {t("resize.summary", {
                fromWidth: original.width,
                fromHeight: original.height,
                toWidth: size.width,
                toHeight: size.height,
              })}
            </p>
          )}
          <p
            className={`mt-1 text-sm ${isWarning ? "text-amber-700 dark:text-amber-300" : "text-neutral-600 dark:text-neutral-400"}`}
          >
            {status}
          </p>
        </div>

        <OutputFolder
          ns="resize"
          outputDir={settings.outputDir}
          onChoose={onChooseFolder}
          onUseSame={() => onChange({ outputDir: null })}
        />
      </fieldset>

      <Button type="submit" variant="primary" disabled={!canSubmit}>
        {t("resize.submit")}
      </Button>
    </form>
  );
}
