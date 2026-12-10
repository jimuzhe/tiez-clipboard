import { describe, expect, it } from "vitest";
import { describeFileKind, formatFileSize, splitFilePath } from "./fileMeta";

describe("fileMeta", () => {
  it("formats byte sizes cleanly", () => {
    expect(formatFileSize(0)).toBe("0 B");
    expect(formatFileSize(842)).toBe("842 B");
    expect(formatFileSize(1536)).toBe("1.5 KB");
    expect(formatFileSize(2_516_582)).toBe("2.4 MB");
    expect(formatFileSize(1_500_000_000)).toBe("1.4 GB");
    expect(formatFileSize(null)).toBe("");
  });

  it("splits POSIX and Windows paths while preserving separators", () => {
    expect(splitFilePath("/Users/demo/Documents/2026 Q4 产品规划.pdf")).toEqual({
      fileName: "2026 Q4 产品规划.pdf",
      dirPath: "/Users/demo/Documents",
      extension: "pdf",
    });
    expect(splitFilePath("C:\\Users\\demo\\Notes\\todo.md")).toEqual({
      fileName: "todo.md",
      dirPath: "C:\\Users\\demo\\Notes",
      extension: "md",
    });
    expect(splitFilePath("/Users/demo/Projects/TieZ/")).toEqual({
      fileName: "TieZ",
      dirPath: "/Users/demo/Projects",
      extension: "",
    });
  });

  it("describes file kinds in Chinese and English", () => {
    expect(describeFileKind("pdf", false, "zh")).toBe("PDF 文档");
    expect(describeFileKind("pdf", false, "en")).toBe("PDF Document");
    expect(describeFileKind("xlsx", false, "zh")).toBe("Excel 表格");
    expect(describeFileKind("", true, "zh")).toBe("文件夹");
    expect(describeFileKind("", true, "en")).toBe("Folder");
    expect(describeFileKind("rs", false, "zh")).toBe("RS 源码");
  });
});
