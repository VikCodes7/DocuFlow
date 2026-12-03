import type { Dimensions } from "../../../bindings";
import { parsePercent, parsePixels, scale, sizeProblem } from "../../../lib/dimensions";
import { type ImageDetails, resizeImage, type ResizeResult } from "../../../services/images";
import { type BaseSettings, type ToolConfig, useImageTool } from "../shared/useImageTool";

export type ResizeMode = "pixels" | "percent";

export const PERCENT_PRESETS = [25, 50, 75];

export interface Settings extends BaseSettings {
  mode: ResizeMode;
  /** As typed, so half-typed values don't jump around. */
  width: string;
  height: string;
  percent: string;
  keepAspect: boolean;
}

export const originalSize = (details: ImageDetails): Dimensions => ({
  width: details.info.width,
  height: details.info.height,
});

/** Output size for these settings, or `null` while the input isn't a valid size. */
export function targetSize(details: ImageDetails, settings: Settings): Dimensions | null {
  if (settings.mode === "percent") {
    const percent = parsePercent(settings.percent);
    return percent === null ? null : scale(originalSize(details), percent / 100);
  }
  const width = parsePixels(settings.width);
  const height = parsePixels(settings.height);
  return width === null || height === null ? null : { width, height };
}

const config: ToolConfig<Settings, ResizeResult> = {
  initialSettings: { mode: "percent", width: "", height: "", percent: "50", keepAspect: true, outputDir: null },
  // Mode, percentage and aspect lock carry over; pixel fields start at the new image's size.
  settingsFor: (details, previous) => ({
    ...previous,
    width: String(details.info.width),
    height: String(details.info.height),
  }),
  job: (file, details, settings) => {
    const size = targetSize(details, settings);
    if (!size || sizeProblem(size, details.info.format)) return null;
    return (onEvent) => resizeImage({ inputPath: file.path, outputDir: settings.outputDir, size }, onEvent);
  },
};

export function useResizeImage() {
  return useImageTool(config);
}
