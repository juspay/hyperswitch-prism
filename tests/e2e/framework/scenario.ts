import { fileURLToPath } from "node:url";
import type { JsonObject } from "./json.js";

export type ScenarioDefinition = {
  title: string;
  description: string;
  verifies: string;
  requirements: {
    frictionlessThreeDs?: true;
    signedPaymentWebhook?: true;
    connectorAccount: {
      paymentMethodsEnabled: readonly JsonObject[];
    };
  };
};

declare const scenarioBrand: unique symbol;

/** Constructed only by the path-to-catalog resolver. */
export type Scenario<TId extends string = string> = ScenarioDefinition & {
  id: TId;
  readonly [scenarioBrand]: true;
};

const paymentFolders = new Map([
  ["create-confirm", "01-create-confirm"],
  ["capture", "02-capture"],
  ["retrieve", "03-retrieve"],
  ["cancel", "04-cancel"],
  ["incremental-authorization", "05-incremental-authorization"],
]);

export function scenarioSpecPath(id: string): string {
  const parts = id.split("/");
  if (parts[0] === "payments") {
    parts[1] = paymentFolders.get(parts[1]) ?? parts[1];
  }
  return `scenarios/${parts.join("/")}.spec.ts`;
}

/** Binds scenario construction to the one catalog supplied by its catalog module. */
export function createScenarioResolver<const T extends readonly string[]>(
  catalog: T,
): (moduleUrl: string, definition: ScenarioDefinition) => Scenario<T[number]> {
  return (moduleUrl, definition) =>
    resolveScenarioFromFile(moduleUrl, catalog, definition);
}

function resolveScenarioFromFile<const T extends readonly string[]>(
  moduleUrl: string,
  catalog: T,
  definition: ScenarioDefinition,
): Scenario<T[number]> {
  const file = fileURLToPath(moduleUrl).replaceAll("\\", "/");
  const marker = "/scenarios/";
  const markerAt = file.lastIndexOf(marker);
  if (markerAt < 0) {
    throw new Error(
      "Scenario spec must be located under the scenarios directory",
    );
  }

  const relativeFile = file.slice(markerAt + marker.length);
  const suffix = [".spec.ts", ".spec.js"].find((item) =>
    relativeFile.endsWith(item),
  );
  if (!suffix) {
    throw new Error(
      `Scenario file must end in .spec.ts or .spec.js: ${relativeFile}`,
    );
  }

  const physicalId = relativeFile.slice(0, -suffix.length);
  const id = catalog.find((entry) =>
    scenarioSpecPath(entry) === `scenarios/${physicalId}.spec.ts`,
  );
  if (!id) {
    throw new Error(`No catalog entry for scenario: ${physicalId}`);
  }

  for (const field of ["title", "description", "verifies"] as const) {
    if (!definition[field].trim()) {
      throw new Error(`Scenario ${id} requires a nonempty ${field}`);
    }
  }
  return { ...definition, id } as Scenario<T[number]>;
}
