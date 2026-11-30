import { spawnSync } from "node:child_process";
import { accessSync, constants, statSync } from "node:fs";
import { isAbsolute } from "node:path";
import {
  connectorArgument,
  playwrightUiArguments,
  projectsForConnector,
} from "../framework/e2e-command.js";
import { loadConnectors } from "../framework/connector-registry.js";

if (process.env.CI) {
  throw new Error("The interactive E2E runner is unavailable in CI");
}

const credentialPath = process.env.CONNECTOR_AUTH_FILE_PATH;
if (
  !credentialPath ||
  !isAbsolute(credentialPath) ||
  !isReadableFile(credentialPath)
) {
  throw new Error(
    "Set CONNECTOR_AUTH_FILE_PATH to an absolute, readable sandbox credential file",
  );
}

const connectorId = connectorArgument(process.argv.slice(2));
const projects = projectsForConnector(await loadConnectors(), connectorId);
const npm = process.platform === "win32" ? "npm.cmd" : "npm";
const npx = process.platform === "win32" ? "npx.cmd" : "npx";

run(npm, ["run", "stack:up"]);
run(npx, playwrightUiArguments(projects));

function run(command: string, args: string[]): void {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${command} exited ${result.status ?? "without a status"}`);
  }
}

function isReadableFile(path: string): boolean {
  try {
    accessSync(path, constants.R_OK);
    return statSync(path).isFile();
  } catch {
    return false;
  }
}
