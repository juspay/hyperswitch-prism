import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";

type UiSettings = Record<string, string>;

/**
 * Playwright persists project checkboxes independently of CLI --project values.
 * Keep the UI selection aligned with the connector selection made by this runner.
 */
export function selectUiProjects(
  root: string,
  projects: readonly string[],
  env: NodeJS.ProcessEnv = process.env,
): void {
  const settingsFile = playwrightUiSettingsFile(env);
  const settings = readSettings(settingsFile);
  const configFile = relative(
    resolve(root, "scenarios"),
    resolve(root, "playwright.config.ts"),
  );
  settings[`${configFile}:projects`] = JSON.stringify(projects);

  mkdirSync(dirname(settingsFile), { recursive: true });
  writeFileSync(settingsFile, JSON.stringify(settings), "utf8");
}

export function playwrightUiSettingsFile(
  env: NodeJS.ProcessEnv = process.env,
  platform: NodeJS.Platform = process.platform,
  userHome: string = homedir(),
): string {
  const configured = env.PLAYWRIGHT_BROWSERS_PATH;
  if (configured === "0") {
    const packageFile = createRequire(import.meta.url).resolve(
      "playwright-core/package.json",
    );
    return join(
      dirname(packageFile),
      ".local-browsers",
      ".settings",
      "traceviewer.json",
    );
  }
  if (configured && configured !== "0") {
    const registry = isAbsolute(configured)
      ? configured
      : resolve(env.INIT_CWD ?? process.cwd(), configured);
    return join(registry, ".settings", "traceviewer.json");
  }

  const cacheRoot =
    platform === "linux"
      ? (env.XDG_CACHE_HOME ?? join(userHome, ".cache"))
      : platform === "darwin"
        ? join(userHome, "Library", "Caches")
        : platform === "win32"
          ? (env.LOCALAPPDATA ?? join(userHome, "AppData", "Local"))
          : undefined;
  if (!cacheRoot) throw new Error(`Unsupported platform: ${platform}`);
  return join(cacheRoot, "ms-playwright", ".settings", "traceviewer.json");
}

function readSettings(path: string): UiSettings {
  if (!existsSync(path)) return {};
  try {
    const value: unknown = JSON.parse(readFileSync(path, "utf8"));
    return isStringRecord(value) ? value : {};
  } catch {
    return {};
  }
}

function isStringRecord(value: unknown): value is UiSettings {
  return (
    value !== null &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.values(value).every((entry) => typeof entry === "string")
  );
}
