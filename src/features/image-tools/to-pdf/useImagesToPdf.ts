import { useCallback, useEffect, useReducer, useRef } from "react";
import type { CoreError, Progress, SelectedFile } from "../../../bindings";
import { stem } from "../../../lib/fileName";
import {
  cancelJob,
  type ImageDetails,
  imagesToPdf,
  inspectImage,
  onFilesDropped,
  type PdfResult,
  pickImages,
  pickOutputFolder,
  THUMBNAIL_SIZE,
} from "../../../services/images";

export interface Item {
  /** Unique within the list, even if the same file is added twice. */
  id: string;
  file: SelectedFile;
  /** `null` while the image is still being read. */
  details: ImageDetails | null;
}

/** A file that couldn't be added, with the reason. */
export interface Rejected {
  name: string;
  error: CoreError;
}

export type Job =
  | { kind: "idle" }
  | { kind: "running"; jobId: number | null; progress: Progress | null; cancelling: boolean }
  | { kind: "done"; result: PdfResult };

export interface State {
  /** Page order. */
  items: Item[];
  rejected: Rejected[];
  /** What the user typed; only used once `nameEdited` is true. */
  typedName: string;
  nameEdited: boolean;
  outputDir: string | null;
  job: Job;
  error: CoreError | null;
  cancelled: boolean;
}

type Action =
  | { type: "add"; items: Item[] }
  | { type: "inspected"; id: string; details: ImageDetails }
  | { type: "rejected"; id: string; error: CoreError }
  | { type: "move"; from: number; to: number }
  | { type: "remove"; id: string }
  | { type: "clear" }
  | { type: "dismissRejected" }
  | { type: "name"; name: string }
  | { type: "outputDir"; dir: string | null }
  | { type: "start" }
  | { type: "jobQueued"; jobId: number }
  | { type: "progress"; progress: Progress }
  | { type: "cancelling" }
  | { type: "finished"; result: PdfResult }
  | { type: "failed"; error: CoreError }
  | { type: "edit" }
  | { type: "reset" }
  | { type: "error"; error: CoreError };

const initialState: State = {
  items: [],
  rejected: [],
  typedName: "",
  nameEdited: false,
  outputDir: null,
  job: { kind: "idle" },
  error: null,
  cancelled: false,
};

/** Moves the element at `from` to index `to`. */
export function moved<T>(list: T[], from: number, to: number): T[] {
  const next = [...list];
  const [item] = next.splice(from, 1);
  if (item !== undefined) next.splice(to, 0, item);
  return next;
}

function reducer(state: State, action: Action): State {
  const { job } = state;
  const running = job.kind === "running";
  switch (action.type) {
    case "add":
      return running ? state : { ...state, items: [...state.items, ...action.items], error: null, cancelled: false };
    case "inspected":
      return {
        ...state,
        items: state.items.map((it) => (it.id === action.id ? { ...it, details: action.details } : it)),
      };
    case "rejected": {
      const item = state.items.find((it) => it.id === action.id);
      if (!item) return state;
      return {
        ...state,
        items: state.items.filter((it) => it.id !== action.id),
        rejected: [...state.rejected, { name: item.file.name, error: action.error }],
      };
    }
    case "move":
      if (running || action.to < 0 || action.to >= state.items.length) return state;
      return { ...state, items: moved(state.items, action.from, action.to) };
    case "remove":
      return running ? state : { ...state, items: state.items.filter((it) => it.id !== action.id) };
    case "clear":
      return running ? state : { ...state, items: [], rejected: [], error: null };
    case "dismissRejected":
      return { ...state, rejected: [] };
    case "name":
      return { ...state, typedName: action.name, nameEdited: true, error: null };
    case "outputDir":
      return { ...state, outputDir: action.dir, error: null };
    case "start":
      return {
        ...state,
        job: { kind: "running", jobId: null, progress: null, cancelling: false },
        error: null,
        cancelled: false,
      };
    case "jobQueued":
      return running ? { ...state, job: { ...job, jobId: action.jobId } } : state;
    case "progress":
      return running ? { ...state, job: { ...job, progress: action.progress } } : state;
    case "cancelling":
      return running ? { ...state, job: { ...job, cancelling: true } } : state;
    case "finished":
      return running ? { ...state, job: { kind: "done", result: action.result } } : state;
    case "failed":
      if (!running) return state;
      return {
        ...state,
        job: { kind: "idle" },
        error: action.error.code === "Cancelled" ? null : action.error,
        cancelled: action.error.code === "Cancelled",
      };
    case "edit":
      return { ...state, job: { kind: "idle" } };
    case "reset":
      // The chosen folder is kept for the next PDF.
      return { ...initialState, outputDir: state.outputDir };
    case "error":
      return { ...state, error: action.error };
  }
}

/** The name shown in the field: what the user typed, or the first image's name. */
export function shownName(state: State): string {
  if (state.nameEdited) return state.typedName;
  const first = state.items[0];
  return first ? stem(first.file.name) : "";
}

let nextId = 0;

/** Images in, one PDF out (doc §4.3). */
export function useImagesToPdf() {
  const [state, dispatch] = useReducer(reducer, initialState);
  const stateRef = useRef(state);
  useEffect(() => {
    stateRef.current = state;
  });

  // Images are read one at a time, in the order added (the backend makes
  // one preview at a time anyway), so thumbnails appear top to bottom.
  const queue = useRef<Item[]>([]);
  const reading = useRef(false);
  /** Items removed before they were read; skipped by the queue. */
  const dropped = useRef(new Set<string>());
  const readQueue = useCallback(async () => {
    if (reading.current) return;
    reading.current = true;
    for (let item = queue.current.shift(); item; item = queue.current.shift()) {
      if (dropped.current.delete(item.id)) continue;
      const res = await inspectImage(item.file.path, THUMBNAIL_SIZE);
      dispatch(res.ok ? { type: "inspected", id: item.id, details: res.data } : { type: "rejected", id: item.id, error: res.error });
    }
    reading.current = false;
  }, []);

  const add = useCallback(
    (files: SelectedFile[]) => {
      if (stateRef.current.job.kind === "running" || files.length === 0) return;
      const items = files.map((file) => ({ id: `img-${++nextId}`, file, details: null }));
      dispatch({ type: "add", items });
      queue.current.push(...items);
      void readQueue();
    },
    [readQueue],
  );

  useEffect(() => onFilesDropped(add), [add]);

  const choose = useCallback(async () => {
    const res = await pickImages();
    if (!res.ok) dispatch({ type: "error", error: res.error });
    else add(res.data);
  }, [add]);

  const chooseOutputDir = useCallback(async () => {
    const res = await pickOutputFolder();
    if (!res.ok) dispatch({ type: "error", error: res.error });
    else if (res.data) dispatch({ type: "outputDir", dir: res.data });
  }, []);

  const start = useCallback(async () => {
    const current = stateRef.current;
    if (current.job.kind === "running" || current.items.length === 0) return;
    if (current.items.some((it) => !it.details)) return;
    dispatch({ type: "start" });
    const res = await imagesToPdf(
      {
        inputPaths: current.items.map((it) => it.file.path),
        outputDir: current.outputDir,
        outputName: shownName(current),
      },
      (event) => {
        if (event.event === "queued") dispatch({ type: "jobQueued", jobId: event.data.jobId });
        else if (event.event === "progress") dispatch({ type: "progress", progress: event.data });
      },
    );
    dispatch(res.ok ? { type: "finished", result: res.data } : { type: "failed", error: res.error });
  }, []);

  const cancel = useCallback(async () => {
    const job = stateRef.current.job;
    if (job.kind !== "running" || job.jobId === null) return;
    dispatch({ type: "cancelling" });
    await cancelJob(job.jobId);
  }, []);

  return {
    state,
    add,
    choose,
    chooseOutputDir,
    start,
    cancel,
    move: useCallback((from: number, to: number) => dispatch({ type: "move", from, to }), []),
    remove: useCallback((id: string) => {
      if (stateRef.current.job.kind === "running") return;
      if (stateRef.current.items.some((it) => it.id === id && !it.details)) dropped.current.add(id);
      dispatch({ type: "remove", id });
    }, []),
    clear: useCallback(() => {
      if (stateRef.current.job.kind === "running") return;
      for (const it of stateRef.current.items) if (!it.details) dropped.current.add(it.id);
      dispatch({ type: "clear" });
    }, []),
    dismissRejected: useCallback(() => dispatch({ type: "dismissRejected" }), []),
    setName: useCallback((name: string) => dispatch({ type: "name", name }), []),
    useSameFolder: useCallback(() => dispatch({ type: "outputDir", dir: null }), []),
    edit: useCallback(() => dispatch({ type: "edit" }), []),
    reset: useCallback(() => {
      for (const it of stateRef.current.items) if (!it.details) dropped.current.add(it.id);
      dispatch({ type: "reset" });
    }, []),
  };
}
