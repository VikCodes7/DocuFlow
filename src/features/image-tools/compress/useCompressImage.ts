import type { Dimensions, OutputFormat, SelectedFile } from "../../../bindings";
import { KB, MB, type SizeUnit, toBytes } from "../../../lib/format";
import { compressImage, type CompressResult } from "../../../services/images";
import { type BaseSettings, type ToolConfig, useImageTool } from "../shared/useImageTool";

/** Quick choices, in bytes. */
export const TARGET_PRESETS = [100 * KB, 200 * KB, 500 * KB, 1 * MB, 2 * MB, 5 * MB];

export interface Settings extends BaseSettings {
  targetValue: string;
  targetUnit: SizeUnit;
  format: OutputFormat;
  /** Resize to these dimensions before compressing; `null` keeps the size. */
  resize: Dimensions | null;
}

/** Largest preset below the original size, so the default always shrinks it. */
export function defaultTarget(sizeBytes: number): Pick<Settings, "targetValue" | "targetUnit"> {
  // `Array.prototype.at` is ES2022; tsconfig targets ES2021.
  const below = TARGET_PRESETS.filter((p) => p < sizeBytes);
  const bytes = below[below.length - 1] ?? 100 * KB;
  return bytes >= MB ? { targetValue: String(bytes / MB), targetUnit: "mb" } : { targetValue: String(bytes / KB), targetUnit: "kb" };
}

const config: ToolConfig<Settings, CompressResult> = {
  initialSettings: { targetValue: "1", targetUnit: "mb", format: "jpeg", outputDir: null, resize: null },
  settingsFor: (details, previous) => ({
    ...previous,
    ...defaultTarget(details.sizeBytes),
    format: details.info.format === "webp" ? "webp" : "jpeg",
    resize: null,
  }),
  job: (file, _details, settings) => {
    const targetBytes = toBytes(settings.targetValue, settings.targetUnit);
    if (targetBytes === null) return null;
    return (onEvent) =>
      compressImage(
        {
          inputPath: file.path,
          outputDir: settings.outputDir,
          targetBytes,
          format: settings.format,
          resize: settings.resize,
        },
        onEvent,
      );
  },
};

/** `initialFile` is opened straight away, e.g. a file handed over by Resize. */
export function useCompressImage(initialFile?: SelectedFile) {
  return useImageTool(config, initialFile);
}
