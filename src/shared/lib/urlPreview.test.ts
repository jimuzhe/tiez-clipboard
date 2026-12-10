import { describe, expect, it } from "vitest";
import { parseLinkPreview } from "./urlPreview";

describe("urlPreview", () => {
  it("parses https URLs with decoded UTF-8 paths, params, and hash", () => {
    const parsed = parseLinkPreview(
      "https://tiez.app/zh/%E6%96%87%E6%A1%A3/guide?tab=sync&lang=zh#webdav"
    );
    expect(parsed).not.toBeNull();
    expect(parsed?.protocol).toBe("HTTPS");
    expect(parsed?.isSecure).toBe(true);
    expect(parsed?.host).toBe("tiez.app");
    expect(parsed?.pathname).toBe("/zh/文档/guide");
    expect(parsed?.hash).toBe("#webdav");
    expect(parsed?.params).toEqual([
      { key: "tab", value: "sync" },
      { key: "lang", value: "zh" },
    ]);
    expect(parsed?.totalParams).toBe(2);
    expect(parsed?.moreParamsCount).toBe(0);
  });

  it("handles bare www URLs, mailto, and custom schemes", () => {
    const www = parseLinkPreview("www.example.com/docs");
    expect(www?.protocol).toBe("HTTPS");
    expect(www?.host).toBe("www.example.com");
    expect(www?.pathname).toBe("/docs");

    const mail = parseLinkPreview("mailto:hello@tiez.app");
    expect(mail?.protocol).toBe("MAILTO");
    expect(mail?.isMailto).toBe(true);
    expect(mail?.host).toBe("hello@tiez.app");

    const custom = parseLinkPreview("myapp+custom://open/page");
    expect(custom?.protocol).toBe("MYAPP+CUSTOM");
    expect(custom?.isHttp).toBe(false);
    expect(custom?.host).toBe("open");
    expect(custom?.pathname).toBe("/page");
  });

  it("caps long query parameter lists and rejects multiline/invalid strings", () => {
    const manyParams = Array.from({ length: 16 }, (_, i) => `k${i}=v${i}`).join("&");
    const parsed = parseLinkPreview(`https://example.com/?${manyParams}`);
    expect(parsed?.params.length).toBe(12);
    expect(parsed?.totalParams).toBe(16);
    expect(parsed?.moreParamsCount).toBe(4);
    expect(parsed?.pathname).toBe("");

    expect(parseLinkPreview("https://example.com\nhttps://other.com")).toBeNull();
    expect(parseLinkPreview("not a url")).toBeNull();
  });
});
