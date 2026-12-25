import type { components } from "./schema";
import { request } from "./client";

export type ExampleOrg = components["schemas"]["ExampleOrgJson"];

export function createExampleOrg(): Promise<ExampleOrg> {
    return request<ExampleOrg>("/admin/v1/orgs/example", { method: "POST" });
}
