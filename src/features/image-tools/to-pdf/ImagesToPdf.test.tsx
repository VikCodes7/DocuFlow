import type { Channel } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import type { ImageDetails_Serialize, ImagesToPdfResult, JobEvent, SelectedFile } from "../../../bindings";
import { ImagesToPdf } from "./ImagesToPdf";
import { moved } from "./useImagesToPdf";

const MB = 1024 * 1024;

const file = (name: string): SelectedFile => ({ path: `/scans/${name}`, name, sizeBytes: 2 * MB });
const files = [file("receipt-1.jpg"), file("receipt-2.png"), file("receipt-3.jpg")];

const details = (format: "jpeg" | "png"): ImageDetails_Serialize => ({
  info: { format, width: 2480, height: 3508, hasAlpha: false },
  sizeBytes: 2 * MB,
  previewPath: "/cache/previews/thumb.jpg",
});

const result: ImagesToPdfResult = {
  outputPath: "/scans/Receipts.pdf",
  outputName: "Receipts.pdf",
  pageCount: 2,
  jpegsKept: 1,
  inputBytes: 4 * MB,
  outputBytes: 3.9 * MB,
};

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

const inspect: Handler = (args) => details(String(args.path).endsWith(".png") ? "png" : "jpeg");
const send = (args: Record<string, unknown>, event: JobEvent) =>
  (args.events as Channel<JobEvent>).onmessage(event);

/** Page names in list order. */
const pageNames = () =>
  within(screen.getByRole("list", { name: "Pages, in order" }))
    .getAllByRole("listitem")
    .map((li) => li.querySelector("p[title]")?.getAttribute("title"));

async function addImages() {
  fireEvent.click(await screen.findByRole("button", { name: "Choose images…" }));
  await screen.findByRole("list", { name: "Pages, in order" });
  // Wait until every image has been read.
  await waitFor(() => expect(screen.queryByText("Reading…")).not.toBeInTheDocument());
}

describe("ImagesToPdf", () => {
  beforeEach(() => mockConvertFileSrc("macos"));

  it("orders, edits and creates a PDF", async () => {
    const calls = backend({
      pick_input_files: (args) => {
        expect(args).toEqual({ kind: "image", multiple: true });
        return files;
      },
      inspect_image: inspect,
      images_to_pdf: (args) => {
        send(args, { event: "queued", data: { jobId: 3 } });
        send(args, { event: "progress", data: { percent: 40, stage: "processing" } });
        return result;
      },
    });
    render(<ImagesToPdf />);
    await addImages();

    expect(pageNames()).toEqual(["receipt-1.jpg", "receipt-2.png", "receipt-3.jpg"]);
    expect(screen.getByText("3 pages")).toBeInTheDocument();
    // Small thumbnails are requested for the list.
    expect(calls.filter((c) => c.cmd === "inspect_image").map((c) => c.args.previewMaxSide)).toEqual([160, 160, 160]);
    // The name defaults to the first image's.
    expect(screen.getByLabelText("File name")).toHaveValue("receipt-1");

    fireEvent.click(screen.getByRole("button", { name: "Move receipt-1.jpg down" }));
    expect(pageNames()).toEqual(["receipt-2.png", "receipt-1.jpg", "receipt-3.jpg"]);
    expect(screen.getByRole("button", { name: "Move receipt-2.png up" })).toBeDisabled();
    // Untouched, the name follows the new first image.
    expect(screen.getByLabelText("File name")).toHaveValue("receipt-2");

    fireEvent.click(screen.getByRole("button", { name: "Remove receipt-3.jpg" }));
    fireEvent.change(screen.getByLabelText("File name"), { target: { value: "Receipts" } });
    fireEvent.click(screen.getByRole("button", { name: "Create PDF (2 pages)" }));

    expect(await screen.findByText("Done. Created a PDF with 2 pages.")).toBeInTheDocument();
    expect(screen.getByText("Images 4 MB → PDF 3.9 MB")).toBeInTheDocument();
    expect(screen.getByText("1 JPEG photo was added without re-compression.")).toBeInTheDocument();
    expect(screen.getByText("Saved as Receipts.pdf")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "images_to_pdf")?.args.request).toEqual({
      inputPaths: ["/scans/receipt-2.png", "/scans/receipt-1.jpg"],
      outputDir: null,
      outputName: "Receipts",
    });

    // "Change images" goes back to the same list.
    fireEvent.click(screen.getByRole("button", { name: "Change images" }));
    expect(pageNames()).toEqual(["receipt-2.png", "receipt-1.jpg"]);
  });

  it("adds dropped files and explains the ones it can't use", async () => {
    backend({
      inspect_image: (args) =>
        String(args.path).endsWith(".HEIC") ? Promise.reject({ code: "HeicNotSupported" }) : inspect(args),
    });
    render(<ImagesToPdf />);
    await screen.findByRole("button", { name: "Choose images…" });

    await emit("files-dropped", { files: [file("a.jpg"), file("IMG_0001.HEIC"), file("b.png")] });

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("1 file couldn't be added");
    expect(alert).toHaveTextContent("IMG_0001.HEIC: HEIC photos aren't supported yet");
    await waitFor(() => expect(pageNames()).toEqual(["a.jpg", "b.png"]));
    fireEvent.click(within(alert).getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("checks the file name as you type", async () => {
    backend({ pick_input_files: () => files, inspect_image: inspect });
    render(<ImagesToPdf />);
    await addImages();
    const name = screen.getByLabelText("File name");
    const submit = screen.getByRole("button", { name: "Create PDF (3 pages)" });

    fireEvent.change(name, { target: { value: "2026/receipts" } });
    expect(screen.getByText(/can't contain any of these/)).toBeInTheDocument();
    expect(submit).toBeDisabled();
    fireEvent.change(name, { target: { value: "CON" } });
    expect(screen.getByText(/Windows reserves this name/)).toBeInTheDocument();
    fireEvent.change(name, { target: { value: " " } });
    expect(screen.getByText("Enter a file name.")).toBeInTheDocument();
    fireEvent.change(name, { target: { value: "Receipts 2026" } });
    expect(submit).toBeEnabled();
  });

  it("cancels, and explains PDF-wide limits", async () => {
    let finish: ((error: unknown) => void) | undefined;
    let attempt = 0;
    const calls = backend({
      pick_input_files: () => files,
      inspect_image: inspect,
      images_to_pdf: (args) => {
        attempt += 1;
        if (attempt === 2) throw { code: "TooManyPages", details: { limitPages: 2000, actualPages: 2400 } };
        send(args, { event: "queued", data: { jobId: 9 } });
        return new Promise((_, reject) => {
          finish = reject;
        });
      },
      cancel_job: () => {
        finish?.({ code: "Cancelled" });
        return true;
      },
    });
    render(<ImagesToPdf />);
    await addImages();
    fireEvent.click(screen.getByRole("button", { name: "Create PDF (3 pages)" }));

    // While running, the list is locked.
    const cancel = await screen.findByRole("button", { name: "Cancel" });
    expect(screen.getByRole("button", { name: "Remove receipt-1.jpg" })).toBeDisabled();
    await waitFor(() => expect(cancel).toBeEnabled());
    fireEvent.click(cancel);
    expect(await screen.findByText("Cancelled. No PDF was saved.")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "cancel_job")?.args).toEqual({ jobId: 9 });

    fireEvent.click(screen.getByRole("button", { name: "Create PDF (3 pages)" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A PDF can have at most 2,000 pages here. Split the images into several PDFs.",
    );
  });

  it("moves list items", () => {
    expect(moved(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "c", "a", "d"]);
    expect(moved(["a", "b", "c", "d"], 3, 0)).toEqual(["d", "a", "b", "c"]);
    expect(moved(["a", "b"], 1, 1)).toEqual(["a", "b"]);
  });
});
