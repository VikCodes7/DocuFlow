import { useCallback, useEffect, useReducer, useRef } from "react";
import type { CoreError, JobEvent, Progress, SelectedFile } from "../../../bindings";
import type { Result } from "../../../services/app";
import {
  cancelJob,
  type ImageDetails,
  inspectImage,
  onFilesDropped,
  pickImage,
  pickOutputFolder,
} from "../../../services/images";

/** Settings every image tool has. */
export interface BaseSettings {
  /** `null` saves next to the original. */
  outputDir: string | null;
}

export type Step<R> =
  | { kind: "empty" }
  | { kind: "loading"; file: SelectedFile }
  | { kind: "ready"; file: SelectedFile; details: ImageDetails }
  | {
      kind: "running";
      file: SelectedFile;
      details: ImageDetails;
      jobId: number | null;
      progress: Progress | null;
      cancelling: boolean;
    }
  | { kind: "done"; file: SelectedFile; details: ImageDetails; result: R };

export type RunningStep = Extract<Step<unknown>, { kind: "running" }>;

export interface State<S, R> {
  step: Step<R>;
  settings: S;
  /** Error from the last action, shown until the next one. */
  error: CoreError | null;
  /** The last run was cancelled by the user. */
  cancelled: boolean;
}

/** What makes one tool different from another. Define it once, outside components. */
export interface ToolConfig<S extends BaseSettings, R> {
  initialSettings: S;
  /** Settings for a newly opened image, based on the previous ones. */
  settingsFor: (details: ImageDetails, previous: S) => S;
  /** The job to run for these settings, or `null` if they aren't valid. */
  job: (
    file: SelectedFile,
    details: ImageDetails,
    settings: S,
  ) => ((onEvent: (event: JobEvent) => void) => Promise<Result<R>>) | null;
}

type Action<S, R> =
  | { type: "load"; file: SelectedFile }
  | { type: "loaded"; file: SelectedFile; details: ImageDetails; settings: S }
  | { type: "loadFailed"; file: SelectedFile; error: CoreError }
  | { type: "settings"; settings: Partial<S> }
  | { type: "start" }
  | { type: "jobQueued"; jobId: number }
  | { type: "progress"; progress: Progress }
  | { type: "cancelling" }
  | { type: "finished"; result: R }
  | { type: "failed"; error: CoreError }
  | { type: "edit" }
  | { type: "reset"; initialSettings: S }
  | { type: "error"; error: CoreError };

function reducer<S extends BaseSettings, R>(state: State<S, R>, action: Action<S, R>): State<S, R> {
  const { step } = state;
  switch (action.type) {
    case "load":
      return { ...state, step: { kind: "loading", file: action.file }, error: null, cancelled: false };
    case "loaded":
      // Ignore a slow result for a file that's no longer selected.
      if (step.kind !== "loading" || step.file.path !== action.file.path) return state;
      return { ...state, step: { kind: "ready", file: action.file, details: action.details }, settings: action.settings };
    case "loadFailed":
      if (step.kind !== "loading" || step.file.path !== action.file.path) return state;
      return { ...state, step: { kind: "empty" }, error: action.error };
    case "settings":
      return { ...state, settings: { ...state.settings, ...action.settings }, error: null };
    case "start":
      if (step.kind !== "ready") return state;
      return {
        ...state,
        step: { ...step, kind: "running", jobId: null, progress: null, cancelling: false },
        error: null,
        cancelled: false,
      };
    case "jobQueued":
      return step.kind === "running" ? { ...state, step: { ...step, jobId: action.jobId } } : state;
    case "progress":
      return step.kind === "running" ? { ...state, step: { ...step, progress: action.progress } } : state;
    case "cancelling":
      return step.kind === "running" ? { ...state, step: { ...step, cancelling: true } } : state;
    case "finished":
      if (step.kind !== "running") return state;
      return { ...state, step: { kind: "done", file: step.file, details: step.details, result: action.result } };
    case "failed":
      if (step.kind !== "running") return state;
      return {
        ...state,
        step: { kind: "ready", file: step.file, details: step.details },
        error: action.error.code === "Cancelled" ? null : action.error,
        cancelled: action.error.code === "Cancelled",
      };
    case "edit":
      return step.kind === "done" ? { ...state, step: { kind: "ready", file: step.file, details: step.details } } : state;
    case "reset":
      // A chosen output folder is kept for the next image.
      return {
        step: { kind: "empty" },
        settings: { ...action.initialSettings, outputDir: state.settings.outputDir },
        error: null,
        cancelled: false,
      };
    case "error":
      return { ...state, error: action.error };
  }
}

/**
 * One image in, one file out: pick or drop an image, adjust settings, run a
 * job with progress and cancellation, show the result.
 */
export function useImageTool<S extends BaseSettings, R>(config: ToolConfig<S, R>, initialFile?: SelectedFile) {
  const [state, dispatch] = useReducer(
    reducer<S, R>,
    config,
    (c): State<S, R> => ({ step: { kind: "empty" }, settings: c.initialSettings, error: null, cancelled: false }),
  );
  // Callbacks read the latest state and config through refs, so they stay stable.
  const stateRef = useRef(state);
  const configRef = useRef(config);
  useEffect(() => {
    stateRef.current = state;
    configRef.current = config;
  });

  const load = useCallback(async (file: SelectedFile) => {
    dispatch({ type: "load", file });
    const res = await inspectImage(file.path);
    dispatch(
      res.ok
        ? {
            type: "loaded",
            file,
            details: res.data,
            settings: configRef.current.settingsFor(res.data, stateRef.current.settings),
          }
        : { type: "loadFailed", file, error: res.error },
    );
  }, []);

  // Opened once on mount; later changes to `initialFile` are ignored.
  const initialFileRef = useRef(initialFile);
  useEffect(() => {
    if (initialFileRef.current) void load(initialFileRef.current);
  }, [load]);

  // Files dropped on the window, unless a job is running.
  useEffect(
    () =>
      onFilesDropped((files) => {
        const first = files[0];
        if (first && stateRef.current.step.kind !== "running") void load(first);
      }),
    [load],
  );

  const choose = useCallback(async () => {
    const res = await pickImage();
    if (!res.ok) dispatch({ type: "error", error: res.error });
    else if (res.data) void load(res.data);
  }, [load]);

  const chooseOutputDir = useCallback(async () => {
    const res = await pickOutputFolder();
    if (!res.ok) dispatch({ type: "error", error: res.error });
    else if (res.data) dispatch({ type: "settings", settings: { outputDir: res.data } as Partial<S> });
  }, []);

  const setSettings = useCallback((settings: Partial<S>) => dispatch({ type: "settings", settings }), []);

  /** Starts a job. `override` runs with changed settings, e.g. "use the smallest size". */
  const start = useCallback(async (override?: Partial<S>) => {
    const { step, settings: current } = stateRef.current;
    if (step.kind !== "ready") return;
    const settings = { ...current, ...override };
    const job = configRef.current.job(step.file, step.details, settings);
    if (!job) return;
    if (override) dispatch({ type: "settings", settings: override });
    // Before the job starts, so its first events find it running.
    dispatch({ type: "start" });
    const res = await job((event) => {
      if (event.event === "queued") dispatch({ type: "jobQueued", jobId: event.data.jobId });
      else if (event.event === "progress") dispatch({ type: "progress", progress: event.data });
    });
    dispatch(res.ok ? { type: "finished", result: res.data } : { type: "failed", error: res.error });
  }, []);

  const cancel = useCallback(async () => {
    const step = stateRef.current.step;
    if (step.kind !== "running" || step.jobId === null) return;
    dispatch({ type: "cancelling" });
    await cancelJob(step.jobId);
  }, []);

  const edit = useCallback(() => dispatch({ type: "edit" }), []);
  const reset = useCallback(() => dispatch({ type: "reset", initialSettings: configRef.current.initialSettings }), []);

  return { state, choose, chooseOutputDir, setSettings, start, cancel, edit, reset };
}
