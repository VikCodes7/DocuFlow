import { useTranslation } from "react-i18next";
import type { CoreError, Dimensions, SelectedFile } from "../../../bindings";
import { Button } from "../../../components/Button";
import { suggestSmaller } from "../../../lib/dimensions";
import { formatBytes, toBytes } from "../../../lib/format";
import { type CompressResult, previewUrl } from "../../../services/images";
import {
  BeforeAfter,
  describe,
  describeDetails,
  EmptyState,
  ErrorMessage,
  ResultPanel,
  RunningView,
  SourceSummary,
} from "../shared/ImageViews";
import type { Step } from "../shared/useImageTool";
import { CompressSettings } from "./CompressSettings";
import { useCompressImage } from "./useCompressImage";

type CompressStep = Step<CompressResult>;

/** Compress one image to a maximum file size (doc §4.1). */
export function CompressImage({ initialFile }: { initialFile?: SelectedFile } = {}) {
  const { t } = useTranslation();
  const { state, choose, chooseOutputDir, setSettings, start, cancel, edit, reset } = useCompressImage(initialFile);
  const { step, settings, error } = state;
  const current: Dimensions | null =
    step.kind === "ready" ? (settings.resize ?? { width: step.details.info.width, height: step.details.info.height }) : null;
  const targetBytes = toBytes(settings.targetValue, settings.targetUnit);

  return (
    <div className="space-y-6">
      {step.kind === "empty" && <EmptyState ns="compress" onChoose={() => void choose()} />}
      {step.kind === "loading" && <p aria-live="polite">{t("imageTool.loading", { name: step.file.name })}</p>}

      {(step.kind === "ready" || step.kind === "running") && (
        <>
          <SourceSummary
            name={step.file.name}
            details={step.details}
            disabled={step.kind === "running"}
            onChange={() => void choose()}
          />
          <CompressSettings
            details={step.details}
            settings={settings}
            disabled={step.kind === "running"}
            onChange={setSettings}
            onChooseFolder={() => void chooseOutputDir()}
            onSubmit={() => void start()}
          />
        </>
      )}

      {step.kind === "running" && (
        <RunningView
          ns="compress"
          step={step}
          stageLabels={{ encoding: t("compress.stages.encoding") }}
          onCancel={() => void cancel()}
        />
      )}

      {state.cancelled && step.kind === "ready" && (
        <p aria-live="polite" className="text-sm text-neutral-600 dark:text-neutral-400">
          {t("compress.cancelled")}
        </p>
      )}

      {error && (
        <ErrorPanel
          error={error}
          isJpeg={settings.format === "jpeg"}
          // Retries only make sense while an image is open and idle.
          suggestedSize={
            current && targetBytes !== null && error.code === "TargetUnreachable"
              ? suggestSmaller(current, error.details.smallestAchievableBytes, targetBytes)
              : null
          }
          canRetry={step.kind === "ready"}
          onUseSize={(bytes) => {
            // Round up to whole KB so the retry can't fall just short.
            const kb = Math.ceil(bytes / 1024);
            void start({ targetValue: String(kb), targetUnit: "kb" });
          }}
          onTryWebp={() => void start({ format: "webp" })}
          onResize={(resize) => void start({ resize })}
        />
      )}

      {step.kind === "done" && <ResultView step={step} onEdit={edit} onNew={reset} />}
    </div>
  );
}

function ErrorPanel({
  error,
  canRetry,
  isJpeg,
  suggestedSize,
  onUseSize,
  onTryWebp,
  onResize,
}: {
  error: CoreError;
  canRetry: boolean;
  isJpeg: boolean;
  suggestedSize: Dimensions | null;
  onUseSize: (bytes: number) => void;
  onTryWebp: () => void;
  onResize: (size: Dimensions) => void;
}) {
  const { t } = useTranslation();
  if (error.code !== "TargetUnreachable") return <ErrorMessage error={error} />;
  const smallest = error.details.smallestAchievableBytes;
  return (
    <div role="alert" className="rounded-lg bg-amber-50 p-4 text-sm text-amber-900 dark:bg-amber-950 dark:text-amber-100">
      <p className="font-medium">{t("compress.unreachable.title")}</p>
      <p className="mt-1">{t("compress.unreachable.body", { size: formatBytes(t, smallest) })}</p>
      {canRetry && (
        <div className="mt-3 flex flex-wrap gap-2">
          {suggestedSize && (
            <Button onClick={() => onResize(suggestedSize)}>
              {t("compress.unreachable.resize", suggestedSize)}
            </Button>
          )}
          <Button onClick={() => onUseSize(smallest)}>
            {t("compress.unreachable.useSmallest", { size: formatBytes(t, smallest) })}
          </Button>
          {isJpeg && <Button onClick={onTryWebp}>{t("compress.unreachable.tryWebp")}</Button>}
        </div>
      )}
      <p className="mt-3 text-xs">{t("compress.unreachable.resizeHint")}</p>
    </div>
  );
}

function ResultView({ step, onEdit, onNew }: { step: Extract<CompressStep, { kind: "done" }>; onEdit: () => void; onNew: () => void }) {
  const { t } = useTranslation();
  const { result, details } = step;
  const saved = 1 - result.outputBytes / result.inputBytes;

  return (
    <div className="space-y-4" aria-live="polite">
      <ResultPanel
        outputPath={result.outputPath}
        outputName={result.outputName}
        actions={
          <>
            <Button onClick={onEdit}>{t("compress.result.again")}</Button>
            <Button onClick={onNew}>{t("compress.result.new")}</Button>
          </>
        }
      >
        <p className="font-medium">
          {saved > 0
            ? t("compress.result.saved", { percent: Math.round(saved * 100) })
            : t("compress.result.notSmaller")}
        </p>
        <p className="mt-1 text-sm">
          {t("compress.result.sizes", {
            before: formatBytes(t, result.inputBytes),
            after: formatBytes(t, result.outputBytes),
            quality: result.quality,
          })}
        </p>
      </ResultPanel>

      <BeforeAfter
        before={{ src: previewUrl(details.previewPath), caption: describeDetails(t, details) }}
        after={{
          label: t("compress.preview.compressed"),
          src: previewUrl(result.previewPath),
          caption: describe(t, { ...result, sizeBytes: result.outputBytes }),
        }}
      />
    </div>
  );
}
