import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import {
  playwrightUiSettingsFile,
  selectUiProjects,
} from "../../runtime/playwright-ui.js";

test("selects every requested project without removing other UI settings", () => {
  const directory = mkdtempSync(join(tmpdir(), "playwright-ui-settings-"));
  const registry = join(directory, "registry");
  const settingsFile = playwrightUiSettingsFile({
    PLAYWRIGHT_BROWSERS_PATH: registry,
  });
  mkdirSync(join(registry, ".settings"), { recursive: true });
  writeFileSync(
    settingsFile,
    JSON.stringify({ theme: JSON.stringify("dark") }),
  );

  selectUiProjects(
    join(directory, "e2e"),
    ["adyen/merchant_01", "stripe/merchant_01"],
    { PLAYWRIGHT_BROWSERS_PATH: registry },
  );

  const settings = JSON.parse(readFileSync(settingsFile, "utf8")) as Record<
    string,
    string
  >;
  assert.deepEqual(JSON.parse(settings["../playwright.config.ts:projects"]), [
    "adyen/merchant_01",
    "stripe/merchant_01",
  ]);
  assert.equal(settings.theme, JSON.stringify("dark"));
});

test("resolves Playwright UI settings for supported platforms", () => {
  assert.equal(
    playwrightUiSettingsFile({}, "darwin", "/user"),
    "/user/Library/Caches/ms-playwright/.settings/traceviewer.json",
  );
  assert.equal(
    playwrightUiSettingsFile({ XDG_CACHE_HOME: "/cache" }, "linux", "/user"),
    "/cache/ms-playwright/.settings/traceviewer.json",
  );
  assert.equal(
    playwrightUiSettingsFile({ LOCALAPPDATA: "C:\\cache" }, "win32", "C:\\user"),
    "C:\\cache/ms-playwright/.settings/traceviewer.json",
  );
});
