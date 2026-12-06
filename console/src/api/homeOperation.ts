import { request } from "./client";

export type HomeOperationQueue = {
    count: number;
    oldest_waiting_at: number | null;
    department_id: string | null;
    department_name: string | null;
};

export type HomeOperationAgent = {
    agent_id: string;
    name: string;
    count: number;
};

export type HomeOperationAi = {
    count: number;
    by_agent: HomeOperationAgent[];
};

export type HomeOperationTeam = {
    count: number;
    mine: number;
};

export type HomeOperationChannel = {
    channel: string;
    connected: boolean;
    online: boolean;
};

export type HomeOperationChannels = {
    connected: number;
    total: number;
    online: boolean;
    items: HomeOperationChannel[];
};

export type HomeOperation = {
    queue: HomeOperationQueue;
    ai: HomeOperationAi;
    team: HomeOperationTeam;
    channels: HomeOperationChannels;
    generated_at: number;
};

export function homeOperationPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/operation`;
}

export async function loadHomeOperation(org: string): Promise<HomeOperation> {
    return request<HomeOperation>(homeOperationPath(org));
}
