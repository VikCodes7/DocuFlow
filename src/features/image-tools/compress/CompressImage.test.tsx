import type { Channel } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import type { CompressImageResult_Serialize, ImageDetails_Serialize, JobEvent, SelectedFile } from "../../../bindings";
import { CompressImage } from "./CompressImage";

const MB = 1024 * 1024;

const file: SelectedFile = { path: "/photos/holiday.jpg", name: "holiday.jpg", sizeBytes: 3.2 * MB };

const details = (overrides: Partial<ImageDetails_Serialize["info"]> = {}): ImageDetails_Serialize => ({
  info: { format: "jpeg", width: 4032, height: 3024, hasAlpha: false, ...overrides },
  sizeBytes: file.sizeBytes,
  previewPath: "/cache/previews/preview-a.jpg",
});

const result: CompressImageResult_Serialize = {
  outputPath: "/photos/holiday-compressed.jpg",
  outputName: "holiday-compressed.jpg",
  inputBytes: file.sizeBytes,
  outputBytes: 1.6 * MB,
  format: "jpeg",
  quality: 84,
  width: 4032,
  height: 3024,
  previewPath: "/cache/previews/preview-b.jpg",
};

type Handler = (args: Record<string, unknown>) => unknown;

/** Mocks the backend; returns the list of commands called with their arguments. */
function backend(handlers: Record<string, Handler>) {
  const calls: { cmd: string; args: Record<string, unknown> }[] = [];
  mockIPC(
    (cmd, payload) => {
      const args = (payload ?? {}) as Record<string, unknown>;
      calls.push({ cmd, args });
      const handler = handlers[cmd];
      return handler ? handler(args) : null;
    },
    { shouldMockEvents: true },
  );
  return calls;
}

const send = (args: Record<string, unknown>, event: JobEvent) =>
  (args.events as Channel<JobEvent>).onmessage(event);

async function chooseImage() {
  fireEvent.click(await screen.findByRole("button", { name: "Choose image…" }));
  return screen.findByText("4032 × 3024 · JPEG · 3.2 MB");
}

describe("CompressImage", () => {
  beforeEach(() => mockConvertFileSrc("macos"));

  it("compresses a picked image and shows the result", async () => {
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: () => details(),
      compress_image: (args) => {
        send(args, { event: "queued", data: { jobId: 1 } });
        send(args, { event: "progress", data: { percent: 50, stage: "encoding" } });
        return result;
      },
    });
    render(<CompressImage />);
    await chooseImage();

    // Defaults: the largest preset below 3.2 MB, and the input's format.
    expect(screen.getByLabelText("Maximum file size")).toHaveValue("2");
    expect(screen.getByLabelText("Unit")).toHaveValue("mb");
    expect(screen.getByRole("radio", { name: /JPEG/ })).toBeChecked();
    expect(screen.getByText(/stays 4032 × 3024 pixels/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    expect(await screen.findByText("Done. The new file is 50% smaller.")).toBeInTheDocument();
    expect(screen.getByText("3.2 MB → 1.6 MB · quality 84")).toBeInTheDocument();
    expect(screen.getByText("Saved as holiday-compressed.jpg")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "compress_image")?.args.request).toEqual({
      inputPath: file.path,
      outputDir: null,
      targetBytes: 2 * MB,
      format: "jpeg",
      resize: null,
    });

    fireEvent.click(screen.getByRole("button", { name: "Show in folder" }));
    await waitFor(() => expect(calls.some((c) => c.cmd === "reveal_file")).toBe(true));
    expect(calls.find((c) => c.cmd === "reveal_file")?.args).toEqual({ path: result.outputPath });
  });

  it("offers the smallest size and WebP when the target can't be reached", async () => {
    let attempt = 0;
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: () => details(),
      compress_image: () => {
        attempt += 1;
        if (attempt === 1) throw { code: "TargetUnreachable", details: { smallestAchievableBytes: 250_000 } };
        return result;
      },
    });
    render(<CompressImage />);
    await chooseImage();
    fireEvent.change(screen.getByLabelText("Maximum file size"), { target: { value: "100" } });
    fireEvent.change(screen.getByLabelText("Unit"), { target: { value: "kb" } });
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    expect(await screen.findByText("This image can't get that small")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Try WebP" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Compress to 244 KB instead" }));

    expect(await screen.findByText("Done. The new file is 50% smaller.")).toBeInTheDocument();
    const requests = calls.filter((c) => c.cmd === "compress_image").map((c) => c.args.request);
    expect(requests[1]).toMatchObject({ targetBytes: 245 * 1024, format: "jpeg" });
  });

  it("offers to resize when the target can't be reached", async () => {
    let attempt = 0;
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: () => details(),
      compress_image: () => {
        attempt += 1;
        if (attempt === 1) throw { code: "TargetUnreachable", details: { smallestAchievableBytes: 400 * 1024 } };
        return { ...result, width: 1814, height: 1361 };
      },
    });
    render(<CompressImage />);
    await chooseImage();
    fireEvent.change(screen.getByLabelText("Maximum file size"), { target: { value: "100" } });
    fireEvent.change(screen.getByLabelText("Unit"), { target: { value: "kb" } });
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    // 4x too big: half the sides, less a 10% margin.
    fireEvent.click(await screen.findByRole("button", { name: "Resize to 1814 × 1361 and compress" }));

    await screen.findByText("Done. The new file is 50% smaller.");
    const requests = calls.filter((c) => c.cmd === "compress_image").map((c) => c.args.request);
    expect(requests[1]).toMatchObject({ targetBytes: 100 * 1024, resize: { width: 1814, height: 1361 } });

    fireEvent.click(screen.getByRole("button", { name: "Change settings" }));
    expect(screen.getByText("Resizing to 1814 × 1361 first")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Keep original dimensions" }));
    expect(screen.queryByText("Resizing to 1814 × 1361 first")).not.toBeInTheDocument();
  });

  it("cancels a running job", async () => {
    let finish: (() => void) | undefined;
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: () => details(),
      compress_image: (args) => {
        send(args, { event: "queued", data: { jobId: 7 } });
        return new Promise((_, reject) => {
          finish = () => reject({ code: "Cancelled" });
        });
      },
      cancel_job: () => {
        finish?.();
        return true;
      },
    });
    render(<CompressImage />);
    await chooseImage();
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    const cancel = await screen.findByRole("button", { name: "Cancel" });
    await waitFor(() => expect(cancel).toBeEnabled());
    fireEvent.click(cancel);

    expect(await screen.findByText("Compression cancelled. Nothing was saved.")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "cancel_job")?.args).toEqual({ jobId: 7 });
    expect(screen.getByRole("button", { name: "Compress" })).toBeEnabled();
  });

  it("explains unsupported files dropped on the window", async () => {
    backend({ inspect_image: () => Promise.reject({ code: "HeicNotSupported" }) });
    render(<CompressImage />);
    await screen.findByRole("button", { name: "Choose image…" });

    await emit("files-dropped", { files: [{ path: "/photos/IMG_0001.HEIC", name: "IMG_0001.HEIC", sizeBytes: 2 * MB }] });

    expect(await screen.findByRole("alert")).toHaveTextContent("HEIC photos aren't supported yet");
    expect(screen.getByRole("button", { name: "Choose image…" })).toBeInTheDocument();
  });

  it("validates the size and warns about transparency in JPEG", async () => {
    backend({
      pick_input_files: () => [{ ...file, name: "logo.png" }],
      inspect_image: () => details({ format: "png", hasAlpha: true }),
    });
    render(<CompressImage />);
    fireEvent.click(await screen.findByRole("button", { name: "Choose image…" }));
    await screen.findByText("4032 × 3024 · PNG · 3.2 MB");

    expect(screen.getByText(/transparent areas/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("radio", { name: /WebP/ }));
    expect(screen.queryByText(/transparent areas/)).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Maximum file size"), { target: { value: "0" } });
    expect(screen.getByText("Enter a size above zero.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Compress" })).toBeDisabled();
  });
});
