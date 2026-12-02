import { useTranslation } from "react-i18next";
import type { SelectedFile } from "../../../bindings";
import { Button } from "../../../components/Button";
import { formatBytes } from "../../../lib/format";
import { previewUrl, type ResizeResult } from "../../../services/images";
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
import { ResizeSettings } from "./ResizeSettings";
import { useResizeImage } from "./useResizeImage";

/** Resize one image by pixels or percentage (doc §4.2). */
export function ResizeImage({ onCompress }: { onCompress?: (file: SelectedFile) => void }) {
  const { t } = useTranslation();
  const { state, choose, chooseOutputDir, setSettings, start, cancel, edit, reset } = useResizeImage();
  const { step, settings, error } = state;

  return (
    <div className="space-y-6">
      {step.kind === "empty" && <EmptyState ns="resize" onChoose={() => void choose()} />}
      {step.kind === "loading" && <p aria-live="polite">{t("imageTool.loading", { name: step.file.name })}</p>}

      {(step.kind === "ready" || step.kind === "running") && (
        <>
          <SourceSummary
            name={step.file.name}
            details={step.details}
            disabled={step.kind === "running"}
            onChange={() => void choose()}
          />
          <ResizeSettings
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
          ns="resize"
          step={step}
          stageLabels={{ processing: t("resize.stages.processing") }}
          onCancel={() => void cancel()}
        />
      )}

      {state.cancelled && step.kind === "ready" && (
        <p aria-live="polite" className="text-sm text-neutral-600 dark:text-neutral-400">
          {t("resize.cancelled")}
        </p>
      )}

      {error && <ErrorMessage error={error} />}

      {step.kind === "done" && <ResultView step={step} onEdit={edit} onNew={reset} onCompress={onCompress} />}
    </div>
  );
}

function ResultView({
  step,
  onEdit,
  onNew,
  onCompress,
}: {
  step: Extract<Step<ResizeResult>, { kind: "done" }>;
  onEdit: () => void;
  onNew: () => void;
  onCompress?: (file: SelectedFile) => void;
}) {
  const { t } = useTranslation();
  const { result, details } = step;
  return (
    <div className="space-y-4" aria-live="polite">
      <ResultPanel
        outputPath={result.outputPath}
        outputName={result.outputName}
        actions={
          <>
            {onCompress && (
              <Button
                onClick={() =>
                  onCompress({ path: result.outputPath, name: result.outputName, sizeBytes: result.outputBytes })
                }
              >
                {t("resize.result.compress")}
              </Button>
            )}
            <Button onClick={onEdit}>{t("resize.result.again")}</Button>
            <Button onClick={onNew}>{t("resize.result.new")}</Button>
          </>
        }
      >
        <p className="font-medium">{t("resize.result.done", { width: result.width, height: result.height })}</p>
        <p className="mt-1 text-sm">
          {t("resize.result.sizes", {
            before: formatBytes(t, result.inputBytes),
            after: formatBytes(t, result.outputBytes),
          })}
        </p>
      </ResultPanel>

      <BeforeAfter
        before={{ src: previewUrl(details.previewPath), caption: describeDetails(t, details) }}
        after={{
          label: t("resize.preview.resized"),
          src: previewUrl(result.previewPath),
          caption: describe(t, { ...result, sizeBytes: result.outputBytes }),
        }}
      />
    </div>
  );
}
