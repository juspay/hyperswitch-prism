import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  writeFileSync,
} from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadConnectors } from "../framework/connectors/registry.js";

const connectors = await loadConnectors();

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const runtime = resolve(e2eRoot, ".runtime");
const composeFile = resolve(e2eRoot, "stack/compose.yml");
const externalUcsComposeFile = resolve(e2eRoot, "stack/external-ucs.yml");
const versionsFile = resolve(runtime, "versions.json");
const action = process.argv[2];
const requestedHsImage =
  process.env.HS_IMAGE ?? "docker.juspay.io/juspaydotin/hyperswitch-router:nightly";
const ucsImage =
  process.env.UCS_IMAGE ?? "docker.io/juspaydotin/hyperswitch-prism@sha256:56bbd606a8c75d4014eba6e3bbc88a8ba0433aca29949361979037e61dccb367";
const ucsEnvironment = process.env.UCS_ENVIRONMENT ?? "development";
const externalUcsBaseUrl = process.env.E2E_UCS_BASE_URL;
const ucsConnectors = [
  ...new Set(connectors.map((connector) => connector.id)),
].join(",");

if (!new Set(["up", "down"]).has(action)) {
  throw new Error("Use stack.mjs up|down");
}
if (action === "up" && !["development", "sandbox"].includes(ucsEnvironment)) {
  throw new Error(
    "UCS_ENVIRONMENT must be development or sandbox for E2E tests",
  );
}
if (action === "up" && !ucsConnectors) {
  throw new Error("Register at least one E2E connector before starting the stack");
}
if (action === "up" && externalUcsBaseUrl) {
  assertHttpUrl(externalUcsBaseUrl, "E2E_UCS_BASE_URL");
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { stdio: "inherit", ...options });
  if (result.error) throw result.error;
  if (result.status !== 0)
    throw new Error(`${command} exited ${result.status}`);
}

function output(command, args) {
  const result = spawnSync(command, args, { encoding: "utf8" });
  if (result.status !== 0)
    throw new Error(`${command} exited ${result.status}`);
  return result.stdout.trim();
}

function assertHttpUrl(raw, label) {
  let url;
  try {
    url = new URL(raw);
  } catch {
    throw new Error(`${label} must be a valid HTTP URL`);
  }
  if (!new Set(["http:", "https:"]).has(url.protocol)) {
    throw new Error(`${label} must be a valid HTTP URL`);
  }
}

async function sourceCheckout(hsImage) {
  if (process.env.HS_SOURCE_DIR) return resolve(process.env.HS_SOURCE_DIR);

  if (action === "down" && existsSync(versionsFile)) {
    return JSON.parse(readFileSync(versionsFile, "utf8")).hsSourceDir;
  }
  if (action === "down")
    throw new Error("No local E2E stack has been prepared");

  const version = output("docker", [
    "run",
    "--rm",
    "--network",
    "none",
    "--entrypoint",
    "/local/bin/router",
    hsImage,
    "--version",
  ]);
  const reportedRef =
    process.env.HS_REF ?? version.match(/-[0-9a-f]{7,40}-/)?.[0].slice(1, -1);
  if (!reportedRef) {
    throw new Error(
      "Cannot identify the Hyperswitch image revision; set HS_REF or HS_SOURCE_DIR",
    );
  }

  const cached = readdirSync(runtime)
    .map((name) => name.match(/^hyperswitch-([0-9a-f]{40})$/)?.[1])
    .filter((sha) => sha?.startsWith(reportedRef));
  let commit = /^[0-9a-f]{40}$/.test(reportedRef) ? reportedRef : undefined;
  if (!commit && cached.length === 1) commit = cached[0];

  if (!commit) {
    const response = await fetch(
      `https://api.github.com/repos/juspay/hyperswitch/commits/${encodeURIComponent(reportedRef)}`,
      { signal: AbortSignal.timeout(30_000) },
    );
    if (!response.ok) {
      throw new Error(
        `Cannot resolve the Hyperswitch source revision (HTTP ${response.status})`,
      );
    }
    commit = (await response.json()).sha;
  }
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Error("Invalid HS revision");

  const checkout = resolve(runtime, `hyperswitch-${commit}`);
  if (!existsSync(checkout)) {
    const pending = mkdtempSync(resolve(runtime, `hyperswitch-${commit}-`));
    run("git", ["init", "--quiet", pending]);
    run("git", [
      "-C",
      pending,
      "remote",
      "add",
      "origin",
      "https://github.com/juspay/hyperswitch.git",
    ]);
    run("git", [
      "-C",
      pending,
      "fetch",
      "--depth",
      "1",
      "--filter=blob:none",
      "origin",
      commit,
    ]);
    run("git", [
      "-C",
      pending,
      "sparse-checkout",
      "set",
      "config",
      "files",
      "migrations",
      "scripts",
    ]);
    run("git", ["-C", pending, "checkout", "--detach", "FETCH_HEAD"]);
    renameSync(pending, checkout);
  }
  if (output("git", ["-C", checkout, "rev-parse", "HEAD"]) !== commit) {
    throw new Error(
      "Cached Hyperswitch checkout does not match the image revision",
    );
  }
  return checkout;
}

mkdirSync(runtime, { recursive: true });
const savedVersions = action === "down" && existsSync(versionsFile)
  ? JSON.parse(readFileSync(versionsFile, "utf8"))
  : undefined;
const hsImage = action === "up"
  ? pullHsImage(requestedHsImage)
  : savedVersions?.hsImageDigest ?? savedVersions?.hsImage ?? requestedHsImage;
const checkout = await sourceCheckout(hsImage);
if (!checkout || !existsSync(resolve(checkout, "docker-compose.yml"))) {
  throw new Error("The matching Hyperswitch source checkout is unavailable");
}

const dieselConfig = resolve(runtime, "diesel.toml");
if (action === "up") {
  if (!externalUcsBaseUrl) run("docker", ["pull", ucsImage]);
  const hsImageId = imageId(hsImage);
  const ucsImageId = externalUcsBaseUrl ? null : imageId(ucsImage);
  const hsRevision = output("git", ["-C", checkout, "rev-parse", "HEAD"]);
  writeFileSync(
    dieselConfig,
    '[migrations_directory]\ndir = "/app/migrations"\n',
  );
  writeFileSync(
    versionsFile,
    JSON.stringify(
      {
        hsImage: requestedHsImage,
        hsImageDigest: hsImage,
        hsImageId,
        hsRevision,
        ucsImage: externalUcsBaseUrl ? null : ucsImage,
        ucsImageId,
        ucsBaseUrl: externalUcsBaseUrl ?? "http://ucs:8000",
        ucsEnvironment,
        ucsConnectors,
        hsSourceDir: checkout,
      },
      null,
      2,
    ),
  );
}

function pullHsImage(image) {
  run("docker", ["pull", image]);
  if (image.includes("@sha256:")) return image;

  const repository = canonicalRepository(image);
  const digests = JSON.parse(
    output("docker", ["image", "inspect", "--format", "{{json .RepoDigests}}", image]),
  );
  const digest = digests?.find((reference) => {
    const [name, hash] = reference.split("@");
    return canonicalRepository(name) === repository && /^sha256:[0-9a-f]{64}$/.test(hash);
  });
  if (!digest) throw new Error(`Cannot resolve the published digest for ${image}`);
  return digest;
}

// Docker may omit the Docker Hub registry and the library namespace in RepoDigests.
function canonicalRepository(image) {
  const name = image.replace(/:[^/:]+$/, "");
  const [first, ...path] = name.split("/");
  if (path.length && first !== "docker.io" && first !== "index.docker.io" &&
      (first.includes(".") || first.includes(":") || first === "localhost")) {
    return name;
  }
  const repository = first === "docker.io" || first === "index.docker.io"
    ? path.join("/")
    : name;
  return `docker.io/${repository.includes("/") ? repository : `library/${repository}`}`;
}

function imageId(image) {
  const id = output("docker", ["image", "inspect", "--format", "{{.Id}}", image]);
  if (!/^sha256:[0-9a-f]{64}$/.test(id)) {
    throw new Error("Container image has an invalid immutable image ID");
  }
  return id;
}

const compose = [
  "compose",
  "--project-name",
  "ucs-e2e",
  "--project-directory",
  checkout,
  "-f",
  resolve(checkout, "docker-compose.yml"),
  "-f",
  composeFile,
  ...(externalUcsBaseUrl ? ["-f", externalUcsComposeFile] : []),
];
const env = {
  ...process.env,
  HS_IMAGE: hsImage,
  UCS_IMAGE: ucsImage,
  UCS_ENVIRONMENT: ucsEnvironment,
  E2E_UCS_CONNECTORS: ucsConnectors,
  E2E_UCS_BASE_URL: externalUcsBaseUrl ?? "http://ucs:8000",
  E2E_STACK_DIR: resolve(e2eRoot, "stack"),
  E2E_DIESEL_CONFIG: dieselConfig,
};

if (action === "up" && !externalUcsBaseUrl) {
  run("docker", [...compose, "build", "ucs"], { env });
}

run(
  "docker",
  [
    ...compose,
    ...(action === "up"
      ? ["up", "-d", "--wait", "--wait-timeout", "600", "hyperswitch-server"]
      : ["down", "--remove-orphans"]),
  ],
  { env },
);
