import { ForgeApi } from "ui-native";

/** Single JSON boundary to the Rust Forge backend. */
export async function api(route: string, body: unknown = {}): Promise<any> {
  const raw = await ForgeApi.request(route, JSON.stringify(body));
  return JSON.parse(raw);
}
