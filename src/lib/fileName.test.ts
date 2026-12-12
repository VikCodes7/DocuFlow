import { describe, expect, it } from "vitest";
import { baseName, nameProblem, stem } from "./fileName";

describe("fileName", () => {
  it("accepts ordinary names and strips .pdf", () => {
    for (const ok of ["Receipts 2026", "scan.PDF", "Café ☕", "notes. ", "CONSOLE"]) expect(nameProblem(ok)).toBeNull();
    expect(baseName("scan.PDF")).toBe("scan");
    expect(baseName("notes. ")).toBe("notes");
  });

  it("matches the backend's rejections", () => {
    expect(nameProblem("  ")).toBe("empty");
    expect(nameProblem("...")).toBe("empty");
    for (const bad of ["a/b", "a\\b", "what?", "x:y", "tab\there"]) expect(nameProblem(bad)).toBe("invalidChars");
    for (const bad of ["CON", "lpt1.pdf", "nul.txt"]) expect(nameProblem(bad)).toBe("reserved");
    expect(nameProblem("x".repeat(201))).toBe("tooLong");
  });

  it("takes the stem of a file name", () => {
    expect(stem("IMG_0001.JPG")).toBe("IMG_0001");
    expect(stem("archive.tar.gz")).toBe("archive.tar");
    expect(stem(".hidden")).toBe(".hidden");
  });
});
