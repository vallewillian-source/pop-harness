import { useCallback, useEffect, useMemo, useState } from "react";
import type { Agent } from "../../api/agents";
import type { InboxConversation } from "../../api/inbox";
import {
    KIND_WHATSAPP,
    type Integration,
} from "../../api/integrations";
import {
    listMatrixSpaces,
    readMatrixState,
    type Space,
    type MatrixState,
} from "../../api/matrix";
import { listStructure, type Department } from "../../api/structure";
import { personNameFallback } from "../../api/people";
import type { Person } from "../../extensions/registry";
import { usePeople } from "../../hooks/usePeople";
import {
    integrationOwnerKind,
    memberOwnerActorId,
    useHomeData,
    type UseHomeData,
} from "../shell/homeData";

export const SITE_KINDS: readonly string[] = [
    "webchat",
    "web-chat",
    "site",
    "site-chat",
    "website",
    "chat",
];

export const CHANNEL_PHONE_KEYS = ["phone", "telefone", "numero", "number"] as const;

export const CHANNEL_URL_KEYS = [
    "public_url",
    "url",
    "link",
    "address",
    "endereco",
    "domain",
    "dominio",
] as const;

export type ChannelOwner =
    | { kind: "agent"; agent: Agent }
    | { kind: "member"; person: Person }
    | { kind: "none"; department: Department | null };

export type ChannelIntegration = {
    integration: Integration;
    agent: Agent | null;
    department: Department | null;
    owner: ChannelOwner;
};

export type WhatsappConnection = {
    integration: Integration;
    agent: Agent | null;
    department: Department | null;
    owner: ChannelOwner;
    phone: string;
    instance: string;
    state: string;
    connected: boolean;
    unfinished?: boolean;
};

export type SiteConnection = {
    integration: Integration;
    agent: Agent | null;
    department: Department | null;
    url: string;
} | null;

export type ChannelData = {
    home: UseHomeData;
    whatsappChannels: WhatsappConnection[];
    sites: SiteConnection[];
    integrations: ChannelIntegration[];
    connectedCount: number;
};

function configText(integration: Integration, keys: readonly string[]): string {
    const config = integration.configuration;
    if (!config) return "";
    for (const key of keys) {
        const value = config[key];
        if (typeof value === "string" && value.trim()) return value.trim();
    }
    return "";
}

export function whatsappPhone(integration: Integration): string {
    return configText(integration, CHANNEL_PHONE_KEYS);
}

export function whatsappInstance(integration: Integration): string {
    return configText(integration, ["instance", "instance", "name"]);
}

export function siteUrl(integration: Integration): string {
    return configText(integration, CHANNEL_URL_KEYS);
}

export function isSiteKind(kind: string): boolean {
    return SITE_KINDS.includes(kind.trim().toLowerCase());
}

export function isWhatsappKind(kind: string): boolean {
    return kind.trim().toLowerCase() === KIND_WHATSAPP;
}

export function isConnected(integration: Integration): boolean {
    return integration.connection_state === "connected";
}

export function normalizePhoneDigits(value: string | null | undefined): string {
    return (value ?? "").replace(/\D/g, "");
}

export function findConnectedNumberConflict(
    integrations: Integration[],
    currentId: string,
    phone: string | null | undefined,
): Integration | null {
    const digits = normalizePhoneDigits(phone);
    if (digits === "") return null;
    for (const candidate of integrations) {
        if (candidate.id === currentId) continue;
        if (!isWhatsappKind(candidate.kind)) continue;
        if (candidate.connection_state !== "connected") continue;
        if (normalizePhoneDigits(whatsappPhone(candidate)) === digits) return candidate;
    }
    return null;
}

export function isUnfinishedConnection(
    phone: string,
    state: string,
    integrationId: string,
    conversations: readonly InboxConversation[] = [],
): boolean {
    if (phone.trim() !== "") return false;
    if (state === "connected") return false;
    return !conversations.some(
        (conversation) => conversation.integration_id === integrationId,
    );
}

export function integrationDepartment(
    integration: Integration,
    departments: Department[],
): Department | null {
    const value = integration.configuration?.["department_id"];
    if (typeof value !== "string" || value.trim() === "") return null;
    const id = value.trim();
    return departments.find((department) => department.id === id) ?? null;
}

export function resolveChannelPerson(actorId: string, people: readonly Person[]): Person {
    const found = people.find((person) => person.actorId === actorId);
    const name = found?.name.trim() ?? "";
    if (found !== undefined && name !== "") {
        return found.name === name ? found : { ...found, name };
    }
    return { actorId, name: personNameFallback(actorId) };
}

export function channelOwner(
    integration: Integration,
    agent: Agent | null,
    department: Department | null,
    people: readonly Person[],
): ChannelOwner {
    const kind = integrationOwnerKind(integration);
    if (kind === "agent") {
        return agent === null ? { kind: "none", department } : { kind: "agent", agent };
    }
    if (kind === "member") {
        const actorId = memberOwnerActorId(integration);
        return actorId === null
            ? { kind: "none", department }
            : { kind: "member", person: resolveChannelPerson(actorId, people) };
    }
    return { kind: "none", department };
}

export function ownerName(owner: ChannelOwner): string | null {
    if (owner.kind === "agent") return owner.agent.name;
    if (owner.kind === "member") return owner.person.name;
    return null;
}

export function useChannelsData(orgId: string): ChannelData {
    const home = useHomeData(orgId);
    const { data } = home;
    const { people } = usePeople(orgId);

    return useMemo(() => {
        const whatsappChannels: WhatsappConnection[] = [];
        const sites: SiteConnection[] = [];
        const integrations: ChannelIntegration[] = [];
        const agentsById = new Map(
            (data?.agents ?? []).map((agent) => [agent.id, agent]),
        );
        const departments = data?.departments ?? [];

        for (const integration of data?.integrations ?? []) {
            const agentId = integration.agent_id;
            const agent =
                agentId === null || agentId === undefined
                    ? null
                    : (agentsById.get(agentId) ?? null);
            const department = integrationDepartment(integration, departments);
            const owner = channelOwner(integration, agent, department, people);
            const item: ChannelIntegration = { integration, agent, department, owner };
            integrations.push(item);
            if (isWhatsappKind(integration.kind)) {
                const phone = whatsappPhone(integration);
                const state = integration.connection_state;
                whatsappChannels.push({
                    ...item,
                    phone,
                    instance: whatsappInstance(integration),
                    state,
                    connected: isConnected(integration),
                    unfinished: isUnfinishedConnection(
                        phone,
                        state,
                        integration.id,
                        data?.conversations ?? [],
                    ),
                });
            } else if (isSiteKind(integration.kind)) {
                sites.push({
                    integration,
                    agent,
                    department,
                    url: siteUrl(integration),
                });
            }
        }

        return {
            home,
            whatsappChannels,
            sites,
            integrations,
            connectedCount: integrations.filter(({ integration }) =>
                isConnected(integration),
            ).length,
        };
    }, [data, home, people]);
}

export type MatrixOverview = {
    state: MatrixState | null;
    spaces: Space[];
    departments: Department[];
    loading: boolean;
    error: unknown;
    spacesError: unknown;
    reload: () => void;
};

export function useMatrixOverview(orgId: string): MatrixOverview {
    const [state, setState] = useState<MatrixState | null>(null);
    const [spaces, setSpaces] = useState<Space[]>([]);
    const [departments, setDepartments] = useState<Department[]>([]);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<unknown>(null);
    const [spacesError, setSpacesError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);

    useEffect(() => {
        let live = true;
        setLoading(true);
        setError(null);
        Promise.all([
            readMatrixState(orgId),
            listMatrixSpaces(orgId).then(
                (items) => {
                    if (live) setSpaces(items);
                    return null;
                },
                (failure: unknown) => {
                    if (live) {
                        setSpaces([]);
                        setSpacesError(failure);
                    }
                    return failure;
                },
            ),
            listStructure("department", orgId).then(
                (items) => {
                    if (live) setDepartments(items as Department[]);
                    return null;
                },
                () => {
                    if (live) setDepartments([]);
                    return null;
                },
            ),
        ])
            .then(([matrix]) => {
                if (!live) return;
                setState(matrix);
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!live) return;
                setError(failure);
                setLoading(false);
            });
        return () => {
            live = false;
        };
    }, [orgId, tick]);

    const reload = useCallback(() => setTick((value) => value + 1), []);

    return { state, spaces, departments, loading, error, spacesError, reload };
}

export function relativeMoment(
    at: number,
    t: (key: "channels.lastActivityNow" | "channels.lastActivityMinutes" | "channels.lastActivityHours" | "channels.lastActivityDays", values?: Record<string, string | number>) => string,
): string {
    const seconds = Math.max(0, Math.round((Date.now() - at) / 1000));
    if (seconds < 60) return t("channels.lastActivityNow");
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return t("channels.lastActivityMinutes", { count: minutes });
    const hours = Math.floor(minutes / 60);
    if (hours < 24) return t("channels.lastActivityHours", { count: hours });
    const days = Math.floor(hours / 24);
    return t("channels.lastActivityDays", { count: days });
}

export function departmentName(
    departments: Department[],
    id: string | null | undefined,
): string {
    if (!id) return "";
    return departments.find((department) => department.id === id)?.name ?? "";
}

export function activeDepartments(departments: Department[]): Department[] {
    return departments.filter((department) => department.status !== "archived");
}
