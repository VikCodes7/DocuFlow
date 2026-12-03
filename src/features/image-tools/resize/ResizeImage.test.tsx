import type { Channel } from "@tauri-apps/api/core";
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import type { ImageDetails_Serialize, JobEvent, ResizeImageResult_Serialize, SelectedFile } from "../../../bindings";
import ImageToolsPage from "../ImageToolsPage";
import { ResizeImage } from "./ResizeImage";

const MB = 1024 * 1024;

const file: SelectedFile = { path: "/photos/holiday.jpg", name: "holiday.jpg", sizeBytes: 3.2 * MB };

const details = (overrides: Partial<ImageDetails_Serialize["info"]> = {}): ImageDetails_Serialize => ({
  info: { format: "jpeg", width: 4032, height: 3024, hasAlpha: false, ...overrides },
  sizeBytes: file.sizeBytes,
  previewPath: "/cache/previews/preview-a.jpg",
});

const result = (width: number, height: number): ResizeImageResult_Serialize => ({
  outputPath: "/photos/holiday-resized.jpg",
  outputName: "holiday-resized.jpg",
  inputBytes: file.sizeBytes,
  outputBytes: 1.5 * MB,
  format: "jpeg",
  width,
  height,
  previewPath: "/cache/previews/preview-b.jpg",
});

type Handler = (args: Record<string, unknown>) => unknown;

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

const resizeRequest = (calls: ReturnType<typeof backend>) => calls.find((c) => c.cmd === "resize_image")?.args.request;

async function chooseImage() {
  fireEvent.click(await screen.findByRole("button", { name: "Choose image…" }));
  return screen.findByText("4032 × 3024 · JPEG · 3.2 MB");
}

describe("ResizeImage", () => {
  beforeEach(() => mockConvertFileSrc("macos"));

  it("resizes by percentage and shows the result", async () => {
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: () => details(),
      resize_image: (args) => {
        send(args, { event: "queued", data: { jobId: 1 } });
        send(args, { event: "progress", data: { percent: 30, stage: "processing" } });
        return result(2016, 1512);
      },
    });
    render(<ResizeImage />);
    await chooseImage();

    // Default: 50%.
    expect(screen.getByLabelText("Percentage of original size")).toHaveValue("50");
    expect(screen.getByText("4032 × 3024 → 2016 × 1512 pixels")).toBeInTheDocument();
    expect(screen.getByText(/Resizing changes the dimensions\. The file is saved as JPEG/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "25%" }));
    expect(screen.getByText("4032 × 3024 → 1008 × 756 pixels")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "50%" }));
    fireEvent.click(screen.getByRole("button", { name: "Resize" }));

    expect(await screen.findByText("Done. The image is now 2016 × 1512 pixels.")).toBeInTheDocument();
    expect(screen.getByText("3.2 MB → 1.5 MB")).toBeInTheDocument();
    expect(screen.getByText("Saved as holiday-resized.jpg")).toBeInTheDocument();
    expect(resizeRequest(calls)).toEqual({
      inputPath: file.path,
      outputDir: null,
      size: { width: 2016, height: 1512 },
    });
  });

  it("resizes by pixels with and without the aspect ratio lock", async () => {
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: () => details(),
      resize_image: () => result(1000, 500),
    });
    render(<ResizeImage />);
    await chooseImage();
    fireEvent.click(screen.getByRole("radio", { name: "Pixels" }));

    const width = screen.getByLabelText("Width");
    const height = screen.getByLabelText("Height");
    expect(width).toHaveValue("4032");
    fireEvent.change(width, { target: { value: "1000" } });
    expect(height).toHaveValue("750");

    fireEvent.click(screen.getByRole("checkbox", { name: "Keep aspect ratio" }));
    fireEvent.change(height, { target: { value: "500" } });
    expect(width).toHaveValue("1000");
    fireEvent.click(screen.getByRole("button", { name: "Resize" }));

    await screen.findByText("Done. The image is now 1000 × 500 pixels.");
    expect(resizeRequest(calls)).toMatchObject({ size: { width: 1000, height: 500 } });
  });

  it("explains sizes that can't be used", async () => {
    backend({
      pick_input_files: () => [{ ...file, name: "banner.webp" }],
      inspect_image: () => details({ format: "webp" }),
    });
    render(<ResizeImage />);
    fireEvent.click(await screen.findByRole("button", { name: "Choose image…" }));
    await screen.findByText("4032 × 3024 · WebP · 3.2 MB");
    const percent = screen.getByLabelText("Percentage of original size");
    const submit = screen.getByRole("button", { name: "Resize" });

    fireEvent.change(percent, { target: { value: "0" } });
    expect(screen.getByText("Enter a percentage above zero.")).toBeInTheDocument();
    expect(submit).toBeDisabled();

    fireEvent.change(percent, { target: { value: "150" } });
    expect(screen.getByText(/Enlarging can't add detail/)).toBeInTheDocument();
    expect(submit).toBeEnabled();

    // 4032 x 4.1 = 16 531 px: over WebP's limit, though under 100 MP.
    fireEvent.change(percent, { target: { value: "410" } });
    expect(screen.getByText(/WebP images can be at most 16,383 pixels wide or tall/)).toBeInTheDocument();
    expect(submit).toBeDisabled();

    fireEvent.change(percent, { target: { value: "100" } });
    expect(screen.getByText(/That's the current size/)).toBeInTheDocument();
  });

  it("hands the resized file to Compress", async () => {
    const calls = backend({
      pick_input_files: () => [file],
      inspect_image: (args) =>
        args.path === file.path
          ? details()
          : { ...details(), info: { ...details().info, width: 2016, height: 1512 }, sizeBytes: 1.5 * MB },
      resize_image: () => result(2016, 1512),
    });
    render(<ImageToolsPage />);
    fireEvent.click(screen.getByRole("tab", { name: "Resize" }));
    await chooseImage();
    fireEvent.click(screen.getByRole("button", { name: "Resize" }));
    fireEvent.click(await screen.findByRole("button", { name: "Compress this to a file size" }));

    expect(screen.getByRole("tab", { name: "Compress to size" })).toHaveAttribute("aria-selected", "true");
    expect(await screen.findByText("2016 × 1512 · JPEG · 1.5 MB")).toBeInTheDocument();
    await waitFor(() =>
      expect(calls.filter((c) => c.cmd === "inspect_image").map((c) => c.args.path)).toContain(
        "/photos/holiday-resized.jpg",
      ),
    );
  });
});
