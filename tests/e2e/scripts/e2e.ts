import { spawnSync } from "node:child_process";
import { accessSync, constants, statSync } from "node:fs";
import { isAbsolute } from "node:path";
import {
  parseE2eCommand,
  playwrightArguments,
  projectsForConnector,
} from "../framework/e2e-command.js";
import { loadConnectors } from "../framework/connector-registry.js";

if (process.env.CI) {
  throw new Error("The local E2E runner is unavailable in CI");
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

const command = parseE2eCommand(process.argv.slice(2));
validateTarget(command);
const projects = projectsForConnector(
  await loadConnectors(),
  command.connectorId,
);
const npm = process.platform === "win32" ? "npm.cmd" : "npm";
const npx = process.platform === "win32" ? "npx.cmd" : "npx";
const env = commandEnvironment(command);

if (!command.hsBaseUrl) run(npm, ["run", "stack:up"], env);
run(npx, playwrightArguments(projects, command.headless), env);

function run(command: string, args: string[], env: NodeJS.ProcessEnv): void {
  const result = spawnSync(command, args, { stdio: "inherit", env });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${command} exited ${result.status ?? "without a status"}`);
  }
}

function commandEnvironment(
  command: ReturnType<typeof parseE2eCommand>,
): NodeJS.ProcessEnv {
  if (command.hsTag && process.env.HS_IMAGE) {
    throw new Error("Use either --hs-tag or HS_IMAGE, not both");
  }
  if (command.ucsTag && process.env.UCS_IMAGE) {
    throw new Error("Use either --ucs-tag or UCS_IMAGE, not both");
  }
  return {
    ...process.env,
    ...(command.hsBaseUrl
      ? { HS_BASE_URL: command.hsBaseUrl, E2E_EXTERNAL_HS: "true" }
      : {}),
    ...(command.ucsBaseUrl ? { E2E_UCS_BASE_URL: command.ucsBaseUrl } : {}),
    ...(command.hsTag
      ? {
          HS_IMAGE:
            `docker.juspay.io/juspaydotin/hyperswitch-router:${command.hsTag}`,
        }
      : {}),
    ...(command.ucsTag
      ? {
          UCS_IMAGE:
            `docker.io/juspaydotin/hyperswitch-prism:${command.ucsTag}`,
        }
      : {}),
  };
}

function validateTarget(command: ReturnType<typeof parseE2eCommand>): void {
  if (command.hsBaseUrl) {
    const host = new URL(command.hsBaseUrl).hostname;
    const loopback = new Set(["localhost", "127.0.0.1", "::1", "[::1]"]);
    if (!loopback.has(host) && !process.env.HS_ADMIN_API_KEY) {
      throw new Error("Remote --hs targets require HS_ADMIN_API_KEY");
    }
  }
  if (command.ucsBaseUrl) {
    const host = new URL(command.ucsBaseUrl).hostname;
    if (new Set(["localhost", "127.0.0.1", "::1", "[::1]"]).has(host)) {
      throw new Error(
        "--ucs is reached from the HS container; use host.docker.internal instead of localhost",
      );
    }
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
