import { spawnSync } from "node:child_process";
import { accessSync, constants, readFileSync, statSync } from "node:fs";
import { dirname, isAbsolute, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  parseE2eCommand,
  playwrightArguments,
  projectsForConnector,
  ucsUrlForHsContainer,
} from "../framework/runtime/command.js";
import { selectUiProjects } from "../framework/runtime/playwright-ui.js";
import { loadConnectors } from "../framework/connectors/registry.js";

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
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

if (!command.hsBaseUrl) {
  run(npm, ["run", "stack:up"], env);
  applyManagedTargetMetadata(env, command);
} else {
  await checkExternalHs(command.hsBaseUrl);
}
if (!command.headless) selectUiProjects(root, projects, env);
run(npx, playwrightArguments(projects, command.headless), env);

async function checkExternalHs(baseUrl: string): Promise<void> {
  let response: Response;
  try {
    response = await fetch(
      new URL("health", `${baseUrl.replace(/\/$/, "")}/`),
      {
        signal: AbortSignal.timeout(10_000),
        redirect: "error",
      },
    );
  } catch {
    throw new Error(
      "HS readiness check failed. Check the selected test URL and network access.",
    );
  }
  await response.body?.cancel();
  if (response.ok) {
    console.log("HS readiness check passed.");
  } else if ([401, 403, 404, 405].includes(response.status)) {
    // External gateways may not expose the health endpoint.
    console.log(
      "HS is reachable. The health endpoint is not exposed on this target.",
    );
  } else {
    throw new Error(`HS readiness check returned HTTP ${response.status}.`);
  }
}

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
      : { HS_BASE_URL: "http://127.0.0.1:8080", HS_PORT: "8080" }),
    ...(command.ucsBaseUrl
      ? { E2E_UCS_BASE_URL: ucsUrlForHsContainer(command.ucsBaseUrl) }
      : {}),
    ...(command.hsTag
      ? {
          HS_IMAGE: `docker.juspay.io/juspaydotin/hyperswitch-router:${command.hsTag}`,
        }
      : {}),
    ...(command.ucsTag
      ? {
          UCS_IMAGE: `docker.io/juspaydotin/hyperswitch-prism:${command.ucsTag}`,
        }
      : {}),
    ...(command.hsBaseUrl
      ? {
          E2E_TARGET_MODE: "External HS with HS-owned UCS",
          E2E_HS_REVISION:
            process.env.HS_REVISION ??
            "Externally managed; revision not provided",
          E2E_UCS_REVISION: "Owned by the external HS target",
        }
      : {}),
  };
}

function applyManagedTargetMetadata(
  env: NodeJS.ProcessEnv,
  command: ReturnType<typeof parseE2eCommand>,
): void {
  const versions = JSON.parse(
    readFileSync(resolve(root, ".runtime/versions.json"), "utf8"),
  ) as {
    hsImage: string;
    hsImageDigest: string;
    hsRevision: string;
    ucsImageId: string | null;
  };
  env.E2E_TARGET_MODE = command.ucsBaseUrl
    ? "Managed HS with developer-run UCS"
    : "Managed HS with managed UCS";
  env.E2E_HS_REVISION = `${versions.hsRevision} (${versions.hsImage} → ${versions.hsImageDigest})`;
  env.E2E_UCS_REVISION = command.ucsBaseUrl
    ? (process.env.UCS_REVISION ?? "Developer process; revision not provided")
    : (versions.ucsImageId ?? "Managed UCS image ID unavailable");
}

function validateTarget(command: ReturnType<typeof parseE2eCommand>): void {
  if (!command.hsBaseUrl && process.env.HS_PORT && process.env.HS_PORT !== "8080") {
    throw new Error(
      "The managed HS stack advertises port 8080 for browser redirects. Use port 8080 or select a configured external target with --hs.",
    );
  }
  if (command.hsBaseUrl) {
    const host = new URL(command.hsBaseUrl).hostname;
    const loopback = new Set(["localhost", "127.0.0.1", "::1", "[::1]"]);
    if (!loopback.has(host) && !process.env.HS_ADMIN_API_KEY) {
      throw new Error("Remote --hs targets require HS_ADMIN_API_KEY");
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
