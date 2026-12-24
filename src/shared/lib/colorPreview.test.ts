import { describe, expect, it } from "vitest";
import { parseColorString, parseStandaloneColor } from "./colorPreview";

describe("colorPreview", () => {
  it("parses 6-digit hex and computes RGB, HSL, and contrast", () => {
    const parsed = parseColorString("#4F7DFF");
    expect(parsed).not.toBeNull();
    expect(parsed?.format).toBe("HEX");
    expect(parsed?.r).toBe(79);
    expect(parsed?.g).toBe(125);
    expect(parsed?.b).toBe(255);
    expect(parsed?.hasAlpha).toBe(false);
    expect(parsed?.hex).toBe("#4F7DFF");
    expect(parsed?.rgbCopy).toBe("rgb(79, 125, 255)");
    expect(parsed?.hslDisplay).toBe("224°, 100%, 65%");
    expect(parsed?.heroTextTone).toBe("light");
  });

  it("parses 3-digit, 4-digit, and 8-digit hex with alpha", () => {
    const short = parseColorString("#0f8");
    expect(short?.hex).toBe("#00FF88");
    expect(short?.heroTextTone).toBe("dark");

    const alpha8 = parseColorString("#4F7DFF80");
    expect(alpha8?.format).toBe("HEXA");
    expect(alpha8?.hasAlpha).toBe(true);
    expect(alpha8?.alphaPercent).toBe("50%");
    expect(alpha8?.hex).toBe("#4F7DFF80");
  });

  it("parses comma and CSS4 space-slash rgb/hsl syntax", () => {
    const rgba = parseColorString("rgba(79, 125, 255, 0.8)");
    expect(rgba?.format).toBe("RGBA");
    expect(rgba?.hex).toBe("#4F7DFFCC");
    expect(rgba?.alphaPercent).toBe("80%");

    const css4Rgb = parseColorString("rgb(79 125 255 / 50%)");
    expect(css4Rgb?.format).toBe("RGBA");
    expect(css4Rgb?.alphaPercent).toBe("50%");

    const css4Hsl = parseColorString("hsl(224deg 100% 65%)");
    expect(css4Hsl?.format).toBe("HSL");
    expect(css4Hsl?.r).toBeGreaterThanOrEqual(75);
    expect(css4Hsl?.r).toBeLessThanOrEqual(82);
    expect(css4Hsl?.b).toBe(255);
  });

  it("rejects out-of-range channels, malformed values, and non-text types", () => {
    expect(parseColorString("rgb(300, 0, 0)")).toBeNull();
    expect(parseColorString("rgb(foo, bar, baz)")).toBeNull();
    expect(parseColorString("hsl(200, 150%, 50%)")).toBeNull();
    expect(parseColorString("#12345")).toBeNull();
    expect(parseColorString("#4F7DFF\n#000000")).toBeNull();
    expect(parseStandaloneColor("url", "#4F7DFF")).toBeNull();
    expect(parseStandaloneColor("text", "#4F7DFF")?.hex).toBe("#4F7DFF");
    expect(parseStandaloneColor("code", "rgb(15, 23, 42)")?.hex).toBe("#0F172A");
  });
});
