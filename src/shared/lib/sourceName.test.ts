import { describe, expect, it } from "vitest";
import { MAX_PHONE_NAME_CHARS, isPhoneSource, phoneNameOf, sourceDisplayName } from "./sourceName";

describe("isPhoneSource", () => {
  it("matches the plain and the named phone source", () => {
    for (const source of ["mobile", " Mobile ", "mobile:工作机", "MOBILE:x"]) {
      expect(isPhoneSource(source)).toBe(true);
    }
  });

  it("does not match apps that merely start with the word", () => {
    for (const source of ["mobile app", "Mobile Safari", "mqtt", "", null, undefined]) {
      expect(isPhoneSource(source)).toBe(false);
    }
  });
});

describe("phoneNameOf", () => {
  it("returns the cleaned name", () => {
    expect(phoneNameOf("mobile:工作机")).toBe("工作机");
    expect(phoneNameOf("mobile:  iPhone\n15\t Pro ")).toBe("iPhone 15 Pro");
    expect(phoneNameOf("mobile:abc\u202Egpj.exe")).toBe("abcgpj.exe");
  });

  it("returns null for an unnamed phone or a name with nothing visible", () => {
    expect(phoneNameOf("mobile")).toBeNull();
    expect(phoneNameOf("mobile:")).toBeNull();
    expect(phoneNameOf("mobile:\u200B \u2066")).toBeNull();
    expect(phoneNameOf("Safari")).toBeNull();
  });

  it("caps long names by character, not UTF-16 unit", () => {
    const name = phoneNameOf(`mobile:${"😀".repeat(100)}`)!;
    expect(Array.from(name)).toHaveLength(MAX_PHONE_NAME_CHARS);
  });
});

describe("sourceDisplayName", () => {
  it("shows the phone's name, or the localized label when unnamed", () => {
    expect(sourceDisplayName("mobile:工作机", "手机")).toBe("工作机");
    expect(sourceDisplayName("mobile", "手机")).toBe("手机");
    expect(sourceDisplayName("mobile:", "Phone")).toBe("Phone");
  });

  it("leaves other sources as recorded", () => {
    expect(sourceDisplayName("Google Chrome", "手机")).toBe("Google Chrome");
    expect(sourceDisplayName("mqtt", "手机")).toBe("mqtt");
    expect(sourceDisplayName(undefined, "手机")).toBe("");
  });
});
