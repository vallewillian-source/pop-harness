
import { request } from "./client";
import type { components } from "./schema";

export type MatrixState = components["schemas"]["MatrixStateJson"];
export type Space = components["schemas"]["SpaceJson"];
export type DisabledSpace = components["schemas"]["DisabledSpaceJson"];
export type SpaceInput = components["schemas"]["EnableSpace"];

function base(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/matrix`;
}

export async function readMatrixState(org: string): Promise<MatrixState> {
    return request<MatrixState>(base(org));
}

export function stateVersion(state: MatrixState): number {
    return state.updated_at;
}

export async function updateMatrixModule(
    org: string,
    enabled: boolean,
    version: number,
): Promise<MatrixState> {
    const body: components["schemas"]["EnableDisable"] = { enabled: enabled };
    return request<MatrixState>(base(org), {
        method: "PUT",
        headers: { "if-match": String(version) },
        body: JSON.stringify(body),
    });
}

export async function listMatrixSpaces(org: string): Promise<Space[]> {
    const response = await request<components["schemas"]["SpacesJson"]>(`${base(org)}/spaces`);
    return response.items;
}

export async function linkMatrixSpace(org: string, input: SpaceInput): Promise<Space> {
    const body: SpaceInput = { department_id: input.department_id };
    if (input.space && input.space.trim()) {
        body.space = input.space.trim();
    }
    return request<Space>(`${base(org)}/spaces`, {
        method: "PUT",
        body: JSON.stringify(body),
    });
}

export async function unlinkMatrixSpace(
    org: string,
    department: string,
): Promise<DisabledSpace> {
    return request<DisabledSpace>(`${base(org)}/spaces/${encodeURIComponent(department)}`, {
        method: "DELETE",
    });
}
