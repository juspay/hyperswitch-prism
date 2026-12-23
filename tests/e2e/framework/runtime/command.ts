type ConnectorProject = {
  id: string;
  merchantVariant: string;
};

export type E2eCommand = {
  connectorId: string;
  headless: boolean;
  hsBaseUrl?: string;
  ucsBaseUrl?: string;
  hsTag?: string;
  ucsTag?: string;
};

const valueOptions = new Set(["--hs", "--ucs", "--hs-tag", "--ucs-tag"]);

export function parseE2eCommand(args: readonly string[]): E2eCommand {
  const hasConnector = Boolean(args[0] && !args[0].startsWith("--"));
  const connectorId = hasConnector ? args[0] : "all";

  const values = new Map<string, string>();
  let headless = false;
  for (let index = hasConnector ? 1 : 0; index < args.length; index += 1) {
    const option = args[index];
    if (option === "--headless") {
      if (headless) throw new Error("--headless may be specified only once");
      headless = true;
      continue;
    }
    if (!valueOptions.has(option)) usage();
    const value = args[index + 1];
    if (!value?.trim() || value.startsWith("--")) {
      throw new Error(`${option} requires a value`);
    }
    if (values.has(option)) {
      throw new Error(`${option} may be specified only once`);
    }
    values.set(option, value);
    index += 1;
  }

  const command = {
    connectorId,
    headless,
    hsBaseUrl: values.get("--hs"),
    ucsBaseUrl: values.get("--ucs"),
    hsTag: values.get("--hs-tag"),
    ucsTag: values.get("--ucs-tag"),
  };
  if (command.hsBaseUrl && command.ucsBaseUrl) {
    throw new Error(
      "--ucs is unavailable with --hs; the selected HS owns its UCS routing",
    );
  }
  if (command.hsBaseUrl && (command.hsTag || command.ucsTag)) {
    throw new Error(
      "Image tags are unavailable with --hs because no local stack is started",
    );
  }
  if (command.ucsBaseUrl && command.ucsTag) {
    throw new Error("Use either --ucs or --ucs-tag, not both");
  }
  if (command.hsBaseUrl) validateUrl(command.hsBaseUrl, "--hs");
  if (command.ucsBaseUrl) validateUrl(command.ucsBaseUrl, "--ucs");
  if (command.hsTag) validateTag(command.hsTag, "--hs-tag");
  if (command.ucsTag) validateTag(command.ucsTag, "--ucs-tag");
  return command;
}

export function projectsForConnector(
  connectors: readonly ConnectorProject[],
  connectorId: string,
): string[] {
  if (connectorId === "all") {
    return connectors.map(
      (connector) => `${connector.id}/${connector.merchantVariant}`,
    );
  }

  const projects = connectors
    .filter((connector) => connector.id === connectorId)
    .map((connector) => `${connector.id}/${connector.merchantVariant}`);
  if (projects.length) return projects;

  const available = [...new Set(connectors.map((connector) => connector.id))]
    .sort()
    .join(", ");
  throw new Error(
    `Unknown connector: ${connectorId}. Available connectors: ${available}`,
  );
}

export function playwrightArguments(
  projects: readonly string[],
  headless: boolean,
): string[] {
  return [
    "playwright",
    "test",
    ...(headless ? [] : ["--ui"]),
    ...(projects.length ? ["--project", ...projects] : []),
  ];
}

export function ucsUrlForHsContainer(raw: string): string {
  const url = new URL(raw);
  if (new Set(["localhost", "127.0.0.1", "::1", "[::1]"]).has(url.hostname)) {
    url.hostname = "host.docker.internal";
  }
  return url.toString();
}

function validateUrl(raw: string, option: string): void {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw new Error(`${option} requires a valid HTTP URL`);
  }
  if (!new Set(["http:", "https:"]).has(url.protocol)) {
    throw new Error(`${option} requires a valid HTTP URL`);
  }
}

function validateTag(tag: string, option: string): void {
  if (!/^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$/.test(tag)) {
    throw new Error(`${option} contains an invalid container-image tag`);
  }
}

function usage(): never {
  throw new Error(
    "Usage: npm run e2e -- [connector] [--headless] [--hs <url> | --ucs <url>] [--hs-tag <tag>] [--ucs-tag <tag>]",
  );
}
