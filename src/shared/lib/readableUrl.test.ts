import { describe, expect, it } from "vitest";
import { readableUrl } from "./readableUrl";

describe("readableUrl", () => {
  it("shows encoded non-ASCII text as itself", () => {
    expect(readableUrl("https://zh.wikipedia.org/wiki/%E5%89%AA%E8%B4%B4%E6%9D%BF#%E5%8E%86%E5%8F%B2"))
      .toBe("https://zh.wikipedia.org/wiki/剪贴板#历史");
  });

  it("keeps escapes that stand for URL syntax", () => {
    expect(readableUrl("https://a.com/?q=is%3Aopen&x=a%26b")).toBe("https://a.com/?q=is%3Aopen&x=a%26b");
  });

  it("leaves broken or unsafe escapes encoded", () => {
    expect(readableUrl("https://a.com/%E5%89")).toBe("https://a.com/%E5%89");
    expect(readableUrl("https://a.com/100%")).toBe("https://a.com/100%");
    expect(readableUrl("https://a.com/a%0Ab")).toBe("https://a.com/a%0Ab");
    expect(readableUrl("https://a.com/%E2%80%AEfdp.exe")).toBe("https://a.com/%E2%80%AEfdp.exe");
  });

  it("returns plain URLs untouched", () => {
    expect(readableUrl("https://example.com/project/overview")).toBe("https://example.com/project/overview");
  });
});
