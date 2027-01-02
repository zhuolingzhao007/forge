import { Type, type TSchema } from "typebox";

export type ToolSchema = { description: string; parameters: TSchema };

/// Merge plugin-provided custom tool schemas into a copy of the builtin map.
/// Invalid entries and entries colliding with builtin names are ignored.
export function mergeCustomToolSchemasInto(
  builtin: Record<string, ToolSchema>,
  customTools: unknown,
): Record<string, ToolSchema> {
  const merged: Record<string, ToolSchema> = { ...builtin };
  if (!Array.isArray(customTools)) {
    return merged;
  }
  for (const entry of customTools) {
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) {
      continue;
    }
    const record = entry as Record<string, unknown>;
    const name = record.name;
    if (typeof name !== "string" || name.trim().length === 0) {
      continue;
    }
    if (Object.prototype.hasOwnProperty.call(builtin, name)) {
      continue;
    }
    const description = typeof record.description === "string" ? record.description : "";
    const rawParameters = record.parameters;
    const parameters =
      rawParameters && typeof rawParameters === "object" && !Array.isArray(rawParameters)
        ? rawParameters
        : { type: "object" };
    merged[name] = {
      description,
      // Library boundary: Type.Unsafe accepts a TSchema; plugin parameters are
      // already validated as a JSON-schema object above.
      parameters: Type.Unsafe<unknown>(parameters as unknown as TSchema),
    };
  }
  return merged;
}
