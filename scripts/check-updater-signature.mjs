// Windows and macOS updates are signed with different keys. An app that carries the wrong
// public key can never update itself, so compare the key of every signature with the key
// built into the app.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const platform = (process.env.TIEZ_PLATFORM || process.argv[2] || "").trim().toLowerCase();
if (!["windows", "macos"].includes(platform)) {
  console.error("[check-updater-signature] Set TIEZ_PLATFORM to windows or macos");
  process.exit(1);
}

const decode = (value) => Buffer.from(value, "base64");
// Second line of a minisign key or signature: algorithm (2 bytes), key id (8 bytes), data.
const keyId = (value) => decode(decode(value).toString("utf8").split("\n")[1]).subarray(2, 10).toString("hex");
const pubkeyIn = (file) => {
  const path = resolve(root, "src-tauri", file);
  return existsSync(path) ? JSON.parse(readFileSync(path, "utf8")).plugins?.updater?.pubkey?.trim() : undefined;
};

const expected = keyId(pubkeyIn(`tauri.${platform}.conf.json`) || pubkeyIn("tauri.conf.json"));

const signatures = [];
const target = resolve(root, "src-tauri/target");
const visit = (dir, depth) => {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory() && depth < 6 && !["build", "deps", "incremental", ".fingerprint"].includes(entry.name)) {
      visit(path, depth + 1);
    } else if (entry.isFile() && entry.name.endsWith(".sig") && path.includes("bundle")) {
      signatures.push(path);
    }
  }
};
if (existsSync(target)) visit(target, 0);

if (!signatures.length) {
  console.error("[check-updater-signature] No update signature found");
  process.exit(1);
}
for (const path of signatures) {
  const actual = keyId(readFileSync(path, "utf8").trim());
  if (actual !== expected) {
    console.error(`[check-updater-signature] ${path} is signed with key ${actual}, but the app expects ${expected}`);
    process.exitCode = 1;
  } else {
    console.log(`[check-updater-signature] ${path}: key ${actual} matches`);
  }
}
