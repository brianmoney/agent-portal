// Merge the Android platform config over tauri.conf.json the same way the
// Tauri CLI does for the APK's asset tauri.conf.json. Used by
// scripts/android-build.ps1 when the Windows symlink fallback runs Gradle
// directly (the CLI's inject_resources step is skipped).
import fs from "node:fs";
import path from "node:path";

const [, , basePath, androidPath, outPath] = process.argv;
if (!basePath || !outPath) {
  console.error("usage: node android-merge-config.mjs <base> <android> <out>");
  process.exit(2);
}

function merge(base, override) {
  if (
    base &&
    override &&
    typeof base === "object" &&
    typeof override === "object" &&
    !Array.isArray(base) &&
    !Array.isArray(override)
  ) {
    const out = { ...base };
    for (const key of Object.keys(override)) {
      out[key] = key in base ? merge(base[key], override[key]) : override[key];
    }
    return out;
  }
  return override;
}

const base = JSON.parse(fs.readFileSync(basePath, "utf8"));
const override = fs.existsSync(androidPath)
  ? JSON.parse(fs.readFileSync(androidPath, "utf8"))
  : {};
fs.mkdirSync(path.dirname(outPath), { recursive: true });
fs.writeFileSync(outPath, JSON.stringify(merge(base, override), null, 2));
