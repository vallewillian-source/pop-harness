
import { request } from "./client";
import type { components } from "./schema";
import { formatNumber } from "../i18n/format";

export type LibraryFile = components["schemas"]["FileJson"];

export const LIMIT_FILE_BYTES = 16 * 1024 * 1024;

export const LIMIT_FILE_NAME = 200;

export const LIMIT_FILE_DESCRIPTION = 500;

export const LIMIT_FILE_LIST = 200;

export function sizeInMb(bytes: number): string {
    const megabytes = formatNumber(bytes / (1024 * 1024), {
        minimumFractionDigits: 1,
        maximumFractionDigits: 1,
    });
    return `${megabytes} MB`;
}

function base(org: string, agent: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}/files`;
}

export async function listFiles(org: string, agent: string): Promise<LibraryFile[]> {
    const response = await request<{ items: LibraryFile[]; next_cursor?: string | null }>(
        `${base(org, agent)}?limit=${LIMIT_FILE_LIST}`,
    );
    return response.items;
}

export async function sendFile(
    org: string,
    agent: string,
    file: File,
    name: string,
    description: string,
): Promise<LibraryFile> {
    const parameters = new URLSearchParams({ filename: file.name });
    if (name.trim()) parameters.set("name", name.trim());
    if (description.trim()) parameters.set("description", description.trim());
    return request<LibraryFile>(`${base(org, agent)}?${parameters.toString()}`, {
        method: "POST",
        headers: { "content-type": "application/octet-stream" },
        body: file,
    });
}

export async function deleteFile(org: string, agent: string, id: string): Promise<void> {
    await request<unknown>(`${base(org, agent)}/${encodeURIComponent(id)}`, { method: "DELETE" });
}
