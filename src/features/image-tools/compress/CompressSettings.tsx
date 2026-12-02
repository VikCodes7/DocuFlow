import { useId } from "react";
import { useTranslation } from "react-i18next";
import type { OutputFormat } from "../../../bindings";
import { Button } from "../../../components/Button";
import { formatBytes, KB, MB, type SizeUnit, toBytes } from "../../../lib/format";
import type { ImageDetails } from "../../../services/images";
import { OutputFolder } from "../shared/ImageViews";
import { type Settings, TARGET_PRESETS } from "./useCompressImage";

const FORMATS: OutputFormat[] = ["jpeg", "webp"];

export function CompressSettings({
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
  const ids = { target: useId(), unit: useId(), help: useId() };
  const targetBytes = toBytes(settings.targetValue, settings.targetUnit);
  const invalid = targetBytes === null;
  const alreadySmaller = targetBytes !== null && targetBytes >= details.sizeBytes;
  const losesTransparency = details.info.hasAlpha && settings.format === "jpeg";

  const isPreset = (bytes: number) => targetBytes === bytes;
  const pickPreset = (bytes: number) =>
    onChange(
      bytes >= MB
        ? { targetValue: String(bytes / MB), targetUnit: "mb" }
        : { targetValue: String(bytes / KB), targetUnit: "kb" },
    );

  return (
    <form
      className="space-y-6 rounded-xl border border-neutral-200 bg-white p-5 dark:border-neutral-800 dark:bg-neutral-950"
      onSubmit={(e) => {
        e.preventDefault();
        if (!invalid && !disabled) onSubmit();
      }}
    >
      <fieldset disabled={disabled} className="space-y-6">
        <div>
          <label htmlFor={ids.target} className="block text-sm font-medium">
            {t("compress.target.label")}
          </label>
          <div className="mt-2 flex gap-2">
            <input
              id={ids.target}
              inputMode="decimal"
              value={settings.targetValue}
              onChange={(e) => onChange({ targetValue: e.target.value })}
              aria-invalid={invalid}
              aria-describedby={ids.help}
              className="w-32 rounded-md border border-neutral-300 bg-white px-3 py-1.5 tabular-nums aria-[invalid=true]:border-red-500 dark:border-neutral-600 dark:bg-neutral-900"
            />
            <label htmlFor={ids.unit} className="sr-only">
              {t("compress.target.unit")}
            </label>
            <select
              id={ids.unit}
              value={settings.targetUnit}
              onChange={(e) => onChange({ targetUnit: e.target.value as SizeUnit })}
              className="rounded-md border border-neutral-300 bg-white px-2 py-1.5 dark:border-neutral-600 dark:bg-neutral-900"
            >
              <option value="kb">{t("units.kbShort")}</option>
              <option value="mb">{t("units.mbShort")}</option>
            </select>
          </div>
          <div className="mt-2 flex flex-wrap gap-2" role="group" aria-label={t("compress.target.presets")}>
            {TARGET_PRESETS.map((bytes) => (
              <button
                key={bytes}
                type="button"
                aria-pressed={isPreset(bytes)}
                onClick={() => pickPreset(bytes)}
                className="rounded-full border border-neutral-300 px-3 py-0.5 text-xs hover:bg-neutral-100 aria-pressed:border-blue-600 aria-pressed:bg-blue-50 aria-pressed:text-blue-700 dark:border-neutral-600 dark:hover:bg-neutral-800 dark:aria-pressed:bg-blue-950 dark:aria-pressed:text-blue-200"
              >
                {formatBytes(t, bytes)}
              </button>
            ))}
          </div>
          <p id={ids.help} className="mt-2 text-sm text-neutral-600 dark:text-neutral-400">
            {invalid
              ? t("compress.target.invalid")
              : alreadySmaller
                ? t("compress.target.alreadySmaller", { size: formatBytes(t, details.sizeBytes) })
                : settings.resize
                  ? t("compress.target.helpResized", settings.resize)
                  : t("compress.target.help", { width: details.info.width, height: details.info.height })}
          </p>
          {settings.resize && (
            <div className="mt-2 flex flex-wrap items-center gap-2 text-sm">
              <span>{t("compress.resized.label", settings.resize)}</span>
              <Button onClick={() => onChange({ resize: null })}>{t("compress.resized.remove")}</Button>
            </div>
          )}
        </div>

        <fieldset>
          <legend className="text-sm font-medium">{t("compress.format.label")}</legend>
          <div className="mt-2 grid gap-2 sm:grid-cols-2">
            {FORMATS.map((format) => (
              <label
                key={format}
                className="flex cursor-pointer gap-3 rounded-lg border border-neutral-300 p-3 has-checked:border-blue-600 has-checked:bg-blue-50 dark:border-neutral-700 dark:has-checked:bg-blue-950"
              >
                <input
                  type="radio"
                  name="format"
                  value={format}
                  checked={settings.format === format}
                  onChange={() => onChange({ format })}
                  className="mt-1"
                />
                <span>
                  <span className="block text-sm font-medium">{t(`formats.${format}`)}</span>
                  <span className="block text-xs text-neutral-600 dark:text-neutral-400">
                    {t(`compress.format.${format}`)}
                  </span>
                </span>
              </label>
            ))}
          </div>
          {losesTransparency && (
            <p className="mt-2 text-sm text-amber-700 dark:text-amber-300">{t("compress.format.transparency")}</p>
          )}
        </fieldset>

        <OutputFolder
          ns="compress"
          outputDir={settings.outputDir}
          onChoose={onChooseFolder}
          onUseSame={() => onChange({ outputDir: null })}
        />
      </fieldset>

      <Button type="submit" variant="primary" disabled={invalid || disabled}>
        {t("compress.submit")}
      </Button>
    </form>
  );
}
