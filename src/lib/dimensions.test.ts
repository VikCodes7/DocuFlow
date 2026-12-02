import { describe, expect, it } from "vitest";
import { heightFor, parsePercent, parsePixels, scale, sizeProblem, suggestSmaller, widthFor } from "./dimensions";

describe("dimensions", () => {
  it("parses whole pixels and positive percentages only", () => {
    expect(parsePixels(" 1920 ")).toBe(1920);
    for (const bad of ["", "0", "-5", "12.5", "1e3", "abc"]) expect(parsePixels(bad)).toBeNull();
    expect(parsePercent("33,5")).toBe(33.5);
    for (const bad of ["", "0", "-1", "x"]) expect(parsePercent(bad)).toBeNull();
  });

  it("scales and keeps the aspect ratio, never below 1 px", () => {
    expect(scale({ width: 4032, height: 3024 }, 0.5)).toEqual({ width: 2016, height: 1512 });
    expect(scale({ width: 3000, height: 2 }, 0.1)).toEqual({ width: 300, height: 1 });
    expect(heightFor({ width: 4032, height: 3024 }, 1000)).toBe(750);
    expect(widthFor({ width: 4032, height: 3024 }, 750)).toBe(1000);
  });

  it("flags sizes the backend would refuse", () => {
    expect(sizeProblem({ width: 16_384, height: 10 }, "webp")).toBe("tooLargeForFormat");
    expect(sizeProblem({ width: 16_384, height: 10 }, "jpeg")).toBeNull();
    expect(sizeProblem({ width: 10_001, height: 10_000 }, "png")).toBe("tooManyPixels");
  });

  it("suggests dimensions that shrink the file to the target, with a margin", () => {
    // 4x too big -> half the sides, then 10% margin.
    expect(suggestSmaller({ width: 4000, height: 3000 }, 400_000, 100_000)).toEqual({ width: 1800, height: 1350 });
    // Never suggests the same size.
    expect(suggestSmaller({ width: 1000, height: 1000 }, 101, 100).width).toBeLessThanOrEqual(900);
  });
});
