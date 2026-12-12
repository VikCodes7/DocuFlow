import { useId } from "react";
import { useTranslation } from "react-i18next";
import type { CoreError } from "../../../bindings";
import { Button } from "../../../components/Button";
import { nameProblem } from "../../../lib/fileName";
import { formatBytes } from "../../../lib/format";
import { errorMessage } from "../../../services/errors";
import { EmptyState, ErrorMessage, OutputFolder, ResultPanel, RunningView } from "../shared/ImageViews";
import { PageList } from "./PageList";
import { shownName, useImagesToPdf } from "./useImagesToPdf";

/** Combine images into one PDF, one page per image (doc §4.3). */
export function ImagesToPdf() {
  const { t } = useTranslation();
  const tool = useImagesToPdf();
  const { state } = tool;
  const { items, job } = state;
  const running = job.kind === "running";
  const ids = { name: useId(), nameHelp: useId() };

  if (job.kind === "done") {
    const { result } = job;
    return (
      <div className="space-y-4" aria-live="polite">
        <ResultPanel
          outputPath={result.outputPath}
          outputName={result.outputName}
          actions={
            <>
              <Button onClick={tool.edit}>{t("toPdf.result.again")}</Button>
              <Button onClick={tool.reset}>{t("toPdf.result.new")}</Button>
            </>
          }
        >
          <p className="font-medium">{t("toPdf.result.done", { count: result.pageCount })}</p>
          <p className="mt-1 text-sm">
            {t("toPdf.result.sizes", {
              before: formatBytes(t, result.inputBytes),
              after: formatBytes(t, result.outputBytes),
            })}
          </p>
          {result.jpegsKept > 0 && (
            <p className="mt-1 text-sm">{t("toPdf.result.kept", { count: result.jpegsKept })}</p>
          )}
        </ResultPanel>
      </div>
    );
  }

  const name = shownName(state);
  const problem = items.length > 0 ? nameProblem(name) : null;
  const stillReading = items.some((it) => !it.details);
  const canSubmit = items.length > 0 && !stillReading && problem === null && !running;

  return (
    <div className="space-y-6">
      {state.rejected.length > 0 && (
        <div role="alert" className="rounded-lg bg-amber-50 p-4 text-sm text-amber-900 dark:bg-amber-950 dark:text-amber-100">
          <p className="font-medium">{t("toPdf.rejected.title", { count: state.rejected.length })}</p>
          <ul className="mt-2 list-disc space-y-1 pl-5">
            {state.rejected.map((r, i) => (
              <li key={`${r.name}-${i}`}>
                <span className="font-medium">{r.name}</span>: <RejectReason error={r.error} />
              </li>
            ))}
          </ul>
          <Button className="mt-3" onClick={tool.dismissRejected}>
            {t("toPdf.rejected.dismiss")}
          </Button>
        </div>
      )}

      {items.length === 0 ? (
        <EmptyState ns="toPdf" multiple onChoose={() => void tool.choose()} />
      ) : (
        <form
          className="space-y-6 rounded-xl border border-neutral-200 bg-white p-5 dark:border-neutral-800 dark:bg-neutral-950"
          onSubmit={(e) => {
            e.preventDefault();
            if (canSubmit) void tool.start();
          }}
        >
          <div>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-sm font-medium">{t("toPdf.count", { count: items.length })}</h2>
              <div className="flex gap-2">
                <Button onClick={() => void tool.choose()} disabled={running}>
                  {t("toPdf.add")}
                </Button>
                <Button onClick={tool.clear} disabled={running}>
                  {t("toPdf.clear")}
                </Button>
              </div>
            </div>
            <p className="mt-1 text-xs text-neutral-500">{t("toPdf.reorderHint")}</p>
            <div className="mt-3">
              <PageList items={items} disabled={running} onMove={tool.move} onRemove={tool.remove} />
            </div>
          </div>

          <fieldset disabled={running} className="space-y-6">
            <div>
              <label htmlFor={ids.name} className="block text-sm font-medium">
                {t("toPdf.name.label")}
              </label>
              <div className="mt-2 flex items-center gap-1">
                <input
                  id={ids.name}
                  value={name}
                  onChange={(e) => tool.setName(e.target.value)}
                  aria-invalid={problem !== null}
                  aria-describedby={ids.nameHelp}
                  spellCheck={false}
                  className="w-72 max-w-full rounded-md border border-neutral-300 bg-white px-3 py-1.5 aria-[invalid=true]:border-red-500 dark:border-neutral-600 dark:bg-neutral-900"
                />
                <span className="text-sm text-neutral-600 dark:text-neutral-400">.pdf</span>
              </div>
              <p
                id={ids.nameHelp}
                className={`mt-2 text-sm ${problem ? "text-amber-700 dark:text-amber-300" : "text-neutral-600 dark:text-neutral-400"}`}
              >
                {problem ? t(`toPdf.name.${problem}`) : t("toPdf.pageSize")}
              </p>
            </div>

            <OutputFolder
              ns="toPdf"
              outputDir={state.outputDir}
              sameFolderLabel={t("toPdf.output.sameFolder")}
              onChoose={() => void tool.chooseOutputDir()}
              onUseSame={tool.useSameFolder}
            />
          </fieldset>

          <div className="flex flex-wrap items-center gap-3">
            <Button type="submit" variant="primary" disabled={!canSubmit}>
              {t("toPdf.submit", { count: items.length })}
            </Button>
            {stillReading && !running && (
              <span aria-live="polite" className="text-sm text-neutral-600 dark:text-neutral-400">
                {t("toPdf.waitReading")}
              </span>
            )}
          </div>
        </form>
      )}

      {job.kind === "running" && (
        <RunningView
          ns="toPdf"
          step={job}
          stageLabels={{ processing: t("toPdf.stages.processing"), writing: t("toPdf.stages.writing") }}
          onCancel={() => void tool.cancel()}
        />
      )}

      {state.cancelled && (
        <p aria-live="polite" className="text-sm text-neutral-600 dark:text-neutral-400">
          {t("toPdf.cancelled")}
        </p>
      )}

      {state.error && <PdfError error={state.error} />}
    </div>
  );
}

/** Job errors that mean something different for a whole PDF. */
function PdfError({ error }: { error: CoreError }) {
  const { t } = useTranslation();
  if (error.code === "TooManyPages") {
    return (
      <p role="alert" className="rounded-lg bg-red-50 p-3 text-sm text-red-800 dark:bg-red-950 dark:text-red-200">
        {t("toPdf.errors.TooManyPages", { limit: new Intl.NumberFormat().format(error.details.limitPages) })}
      </p>
    );
  }
  if (error.code === "FileTooLarge") {
    return (
      <p role="alert" className="rounded-lg bg-red-50 p-3 text-sm text-red-800 dark:bg-red-950 dark:text-red-200">
        {t("toPdf.errors.FileTooLarge", { limit: formatBytes(t, error.details.limitBytes) })}
      </p>
    );
  }
  return <ErrorMessage error={error} />;
}

function RejectReason({ error }: { error: CoreError }) {
  const { t } = useTranslation();
  return <>{errorMessage(t, error)}</>;
}
