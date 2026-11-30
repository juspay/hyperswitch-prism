type ConnectorProject = {
  id: string;
  merchantVariant: string;
};

export function connectorArgument(args: readonly string[]): string {
  if (args.length !== 1 || !args[0]?.trim()) {
    throw new Error("Usage: npm run e2e -- <connector|all>");
  }
  return args[0];
}

export function projectsForConnector(
  connectors: readonly ConnectorProject[],
  connectorId: string,
): string[] {
  if (connectorId === "all") return [];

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

export function playwrightUiArguments(projects: readonly string[]): string[] {
  return [
    "playwright",
    "test",
    "--ui",
    ...(projects.length ? ["--project", ...projects] : []),
  ];
}
