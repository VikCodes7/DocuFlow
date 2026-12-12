// Image tool calls. Components use these instead of the generated bindings.
import { Channel, convertFileSrc } from "@tauri-apps/api/core";
import {
  commands,
  events,
  type CompressImageRequest_Deserialize,
  type CompressImageResult_Serialize,
  type ImageDetails_Serialize,
  type ImagesToPdfRequest_Deserialize,
  type ImagesToPdfResult,
  type JobEvent,
  type ResizeImageRequest_Deserialize,
  type ResizeImageResult_Serialize,
  type SelectedFile,
} from "../bindings";
import { type Result, unwrap } from "./app";

export type ImageDetails = ImageDetails_Serialize;
export type CompressRequest = CompressImageRequest_Deserialize;
export type CompressResult = CompressImageResult_Serialize;
export type ResizeRequest = ResizeImageRequest_Deserialize;
export type ResizeResult = ResizeImageResult_Serialize;
export type PdfRequest = ImagesToPdfRequest_Deserialize;
export type PdfResult = ImagesToPdfResult;

/** Long edge of list thumbnails, in pixels (2× for high-DPI screens). */
export const THUMBNAIL_SIZE = 160;

/** Opens the native picker for one image. `null` if the user cancelled. */
export async function pickImage(): Promise<Result<SelectedFile | null>> {
  const res = unwrap(await commands.pickInputFiles("image", false));
  return res.ok ? { ok: true, data: res.data[0] ?? null } : res;
}

/** Opens the native picker for several images. Empty if the user cancelled. */
export async function pickImages(): Promise<Result<SelectedFile[]>> {
  return unwrap(await commands.pickInputFiles("image", true));
}

export async function pickOutputFolder(): Promise<Result<string | null>> {
  return unwrap(await commands.pickOutputFolder());
}

/** Details and a preview; `previewMaxSide` asks for a smaller one (e.g. a thumbnail). */
export async function inspectImage(path: string, previewMaxSide?: number): Promise<Result<ImageDetails>> {
  return unwrap(await commands.inspectImage(path, previewMaxSide ?? null));
}

/** Runs a compression job; `onEvent` receives the job id and progress. */
export async function compressImage(
  request: CompressRequest,
  onEvent: (event: JobEvent) => void,
): Promise<Result<CompressResult>> {
  const channel = new Channel<JobEvent>(onEvent);
  return unwrap(await commands.compressImage(request, channel));
}

/** Runs a resize job; `onEvent` receives the job id and progress. */
export async function resizeImage(
  request: ResizeRequest,
  onEvent: (event: JobEvent) => void,
): Promise<Result<ResizeResult>> {
  const channel = new Channel<JobEvent>(onEvent);
  return unwrap(await commands.resizeImage(request, channel));
}

/** Builds a PDF from images in the given order; `onEvent` receives the job id and progress. */
export async function imagesToPdf(request: PdfRequest, onEvent: (event: JobEvent) => void): Promise<Result<PdfResult>> {
  const channel = new Channel<JobEvent>(onEvent);
  return unwrap(await commands.imagesToPdf(request, channel));
}

export async function cancelJob(jobId: number): Promise<boolean> {
  return commands.cancelJob(jobId);
}

export async function openFile(path: string): Promise<Result<null>> {
  return unwrap(await commands.openFile(path));
}

export async function revealFile(path: string): Promise<Result<null>> {
  return unwrap(await commands.revealFile(path));
}

/** Calls `onDrop` with the files dropped on the window. Returns an unsubscribe function. */
export function onFilesDropped(onDrop: (files: SelectedFile[]) => void): () => void {
  let unlisten: (() => void) | null = null;
  let stopped = false;
  void events.filesDropped
    .listen((event) => onDrop(event.payload.files))
    .then((fn) => {
      if (stopped) fn();
      else unlisten = fn;
    });
  return () => {
    stopped = true;
    unlisten?.();
  };
}

/** URL for a preview file written by the backend (served by the asset protocol). */
export function previewUrl(path: string | null | undefined): string | null {
  return path ? convertFileSrc(path) : null;
}
