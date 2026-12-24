import { expect, test, vi } from "vitest";
import { fetchFirstJson, serviceUrls } from "./serviceEndpoints";

const NEW = "https://api.tiezapp.com/api/v1/ping?id=3fa91c0e&v=1.0.0";
const OLD = "https://tiez.name666.top/api/v1/ping?id=3fa91c0e&v=1.0.0";
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

test("either service address asks both, the new one first, with the same id", () => {
  expect(serviceUrls(NEW)).toEqual([NEW, OLD]);
  expect(serviceUrls(OLD)).toEqual([NEW, OLD]);
});

test("a build pointed at another server only asks that server", () => {
  const custom = "http://127.0.0.1:3000/api/v1/ping?v=1.0.0";
  expect(serviceUrls(custom)).toEqual([custom]);
  expect(serviceUrls("https://api.tiezapp.com.example.org/ping")).toHaveLength(1);
});

test("the second address is left alone after an answer", async () => {
  const fetchImpl = vi.fn(async () => json({ status: "ok" }));
  await expect(fetchFirstJson([NEW, OLD], fetchImpl)).resolves.toEqual({ status: "ok" });
  expect(fetchImpl).toHaveBeenCalledTimes(1);
});

test.each([
  ["no connection", async () => { throw new TypeError("Failed to fetch"); }],
  ["a server error", async () => json({}, 502)],
  ["a page instead of data", async () => new Response("<html>", { status: 200 })],
])("%s falls back to the second address", async (_name, first) => {
  const fetchImpl = vi.fn(async (url: string | URL | Request) =>
    url === NEW ? first() : json({ status: "ok" })
  );
  await expect(fetchFirstJson([NEW, OLD], fetchImpl as typeof fetch)).resolves.toEqual({ status: "ok" });
  expect(fetchImpl.mock.calls.map(([url]) => url)).toEqual([NEW, OLD]);
});

test("fails when no address answers", async () => {
  const fetchImpl = vi.fn(async () => json({}, 503));
  await expect(fetchFirstJson([NEW, OLD], fetchImpl)).rejects.toThrow("503");
});
