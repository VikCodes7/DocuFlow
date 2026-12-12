// Screen parts shared by the image tools. Text that differs per tool comes
// from the tool's own i18n block (`ns`), e.g. `compress.empty.title`.
import { type ReactNode, useState } from "react";
import { useTranslation } from "react-i18next";
import type { CoreError, InputFormat, OutputFormat, Progress, Stage } from "../../../bindings";
import { Button } from "../../../components/Button";
import { formatBytes } from "../../../lib/format";
import { errorMessage } from "../../../services/errors";
import { type ImageDetails, openFile, previewUrl, revealFile } from "../../../services/images";

type T = ReturnType<typeof useTranslation>["t"];

/** The tool whose i18n block supplies per-tool text. */
export type ToolNs = "compress" | "resize" | "toPdf";

/** What the progress view needs from a running job. */
export interface RunningJob {
  jobId: number | null;
  progress: Progress | null;
  cancelling: boolean;
}

/** "4032 × 3024 · JPEG · 3.2 MB" */
export function describe(
  t: T,
  image: { width: number; height: number; format: InputFormat | OutputFormat; sizeBytes: number },
): string {
  return t("imageTool.details", {
    width: image.width,
    height: image.height,
    format: t(`formats.${image.format}`),
    size: formatBytes(t, image.sizeBytes),
  });
}

export function describeDetails(t: T, details: ImageDetails): string {
  return describe(t, { ...details.info, sizeBytes: details.sizeBytes });
}

/** `multiple` words the hint and button for choosing several images. */
export function EmptyState({ ns, multiple = false, onChoose }: { ns: ToolNs; multiple?: boolean; onChoose: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="rounded-xl border-2 border-dashed border-neutral-300 p-10 text-center dark:border-neutral-700">
      <h2 className="text-lg font-medium">{t(`${ns}.empty.title`)}</h2>
      <p className="mt-1 text-sm text-neutral-600 dark:text-neutral-400">
        {multiple ? t("imageTool.empty.hintMultiple") : t("imageTool.empty.hint")}
      </p>
      <Button variant="primary" className="mt-4" onClick={onChoose}>
        {multiple ? t("imageTool.empty.chooseMultiple") : t("imageTool.empty.choose")}
      </Button>
      <p className="mt-4 text-xs text-neutral-500">{t("imageTool.empty.private")}</p>
    </div>
  );
}

export function SourceSummary({
  name,
  details,
  disabled,
  onChange,
}: {
  name: string;
  details: ImageDetails;
  disabled: boolean;
  onChange: () => void;
}) {
  const { t } = useTranslation();
  const src = previewUrl(details.previewPath);
  return (
    <div className="flex items-center gap-4 rounded-xl border border-neutral-200 bg-white p-4 dark:border-neutral-800 dark:bg-neutral-950">
      {src ? (
        <img src={src} alt={t("imageTool.preview.original")} className="h-24 w-24 rounded-md object-cover" />
      ) : (
        <div className="h-24 w-24 rounded-md bg-neutral-100 dark:bg-neutral-800" />
      )}
      <div className="min-w-0 flex-1">
        <p className="truncate font-medium" title={name}>
          {name}
        </p>
        <p className="text-sm text-neutral-600 dark:text-neutral-400">{describeDetails(t, details)}</p>
      </div>
      <Button onClick={onChange} disabled={disabled}>
        {t("imageTool.change")}
      </Button>
    </div>
  );
}

export function RunningView({
  ns,
  step,
  stageLabels = {},
  onCancel,
}: {
  ns: ToolNs;
  step: RunningJob;
  /** A tool's own wording for some stages, e.g. "Resizing…" for `processing`. */
  stageLabels?: Partial<Record<Stage, string>>;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const percent = Math.round(step.progress?.percent ?? 0);
  const stage = (s: Stage) => stageLabels[s] ?? t(`stages.${s}`);
  const label = step.cancelling
    ? t("imageTool.cancelling")
    : step.progress
      ? stage(step.progress.stage)
      : t("imageTool.waiting");
  return (
    <div className="rounded-xl border border-neutral-200 bg-white p-4 dark:border-neutral-800 dark:bg-neutral-950">
      <div className="flex items-center justify-between text-sm">
        <span aria-live="polite">{label}</span>
        <span className="tabular-nums text-neutral-500">{percent}%</span>
      </div>
      <progress
        className="mt-2 h-2 w-full overflow-hidden rounded-full [&::-webkit-progress-bar]:bg-neutral-200 [&::-webkit-progress-value]:bg-blue-600 dark:[&::-webkit-progress-bar]:bg-neutral-800"
        max={100}
        value={percent}
        aria-label={t(`${ns}.progress`)}
      />
      <Button className="mt-3" onClick={onCancel} disabled={step.cancelling || step.jobId === null}>
        {t("common.cancel")}
      </Button>
    </div>
  );
}

export function ErrorMessage({ error }: { error: CoreError }) {
  const { t } = useTranslation();
  return (
    <p role="alert" className="rounded-lg bg-red-50 p-3 text-sm text-red-800 dark:bg-red-950 dark:text-red-200">
      {errorMessage(t, error)}
    </p>
  );
}

/** The green "done" panel: a summary, then Open / Show in folder / tool actions. */
export function ResultPanel({
  outputPath,
  outputName,
  children,
  actions,
}: {
  outputPath: string;
  outputName: string;
  children: ReactNode;
  actions: ReactNode;
}) {
  const { t } = useTranslation();
  const [actionError, setActionError] = useState<CoreError | null>(null);
  const run = async (action: (path: string) => Promise<{ ok: boolean; error?: CoreError }>) => {
    const res = await action(outputPath);
    setActionError(res.ok ? null : (res.error ?? null));
  };
  return (
    <div className="rounded-xl border border-green-200 bg-green-50 p-4 dark:border-green-900 dark:bg-green-950">
      {children}
      <p className="mt-1 truncate text-sm text-neutral-600 dark:text-neutral-400" title={outputPath}>
        {t("imageTool.result.savedAs", { name: outputName })}
      </p>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button variant="primary" onClick={() => void run(openFile)}>
          {t("imageTool.result.open")}
        </Button>
        <Button onClick={() => void run(revealFile)}>{t("imageTool.result.reveal")}</Button>
        {actions}
      </div>
      {actionError && (
        <p role="alert" className="mt-2 text-sm text-red-700 dark:text-red-300">
          {errorMessage(t, actionError)}
        </p>
      )}
    </div>
  );
}

/** Original and output side by side. */
export function BeforeAfter({
  before,
  after,
}: {
  before: { src: string | null; caption: string };
  after: { label: string; src: string | null; caption: string };
}) {
  const { t } = useTranslation();
  return (
    <>
      <div className="grid gap-4 sm:grid-cols-2">
        <Preview label={t("imageTool.preview.original")} {...before} />
        <Preview {...after} />
      </div>
      <p className="text-xs text-neutral-500">{t("imageTool.preview.note")}</p>
    </>
  );
}

function Preview({ label, src, caption }: { label: string; src: string | null; caption: string }) {
  return (
    <figure className="overflow-hidden rounded-xl border border-neutral-200 bg-white dark:border-neutral-800 dark:bg-neutral-950">
      <div className="flex aspect-[4/3] items-center justify-center bg-[repeating-conic-gradient(#e5e5e5_0_25%,#fff_0_50%)] bg-[length:16px_16px] dark:bg-[repeating-conic-gradient(#262626_0_25%,#171717_0_50%)]">
        {src && <img src={src} alt={label} className="max-h-full max-w-full object-contain" />}
      </div>
      <figcaption className="p-3 text-sm">
        <span className="font-medium">{label}</span>
        <span className="block text-neutral-600 dark:text-neutral-400">{caption}</span>
      </figcaption>
    </figure>
  );
}

/** "Save to" picker shared by the tools' settings forms. */
export function OutputFolder({
  ns,
  outputDir,
  sameFolderLabel,
  onChoose,
  onUseSame,
}: {
  ns: ToolNs;
  outputDir: string | null;
  /** Replaces "Same folder as the original". */
  sameFolderLabel?: string;
  onChoose: () => void;
  onUseSame: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div>
      <p className="text-sm font-medium">{t("imageTool.output.label")}</p>
      <div className="mt-2 flex flex-wrap items-center gap-2 text-sm">
        <span className="min-w-0 truncate text-neutral-700 dark:text-neutral-300" title={outputDir ?? undefined}>
          {outputDir ?? sameFolderLabel ?? t("imageTool.output.sameFolder")}
        </span>
        <Button onClick={onChoose}>{t("imageTool.output.choose")}</Button>
        {outputDir && <Button onClick={onUseSame}>{t("imageTool.output.useSame")}</Button>}
      </div>
      <p className="mt-1 text-xs text-neutral-500">{t(`${ns}.output.note`)}</p>
    </div>
  );
}
