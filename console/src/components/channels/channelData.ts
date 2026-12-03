import { useCallback, useEffect, useMemo, useState } from "react";
import type { Agente } from "../../api/agents";
import {
    KIND_WHATSAPP,
    type Integracao,
} from "../../api/integrations";
import {
    listMatrixSpaces,
    readMatrixState,
    type Espaco,
    type MatrixState,
} from "../../api/matrix";
import { listStructure, type Departamento } from "../../api/structure";
import { useHomeData, type UseHomeData } from "../shell/homeData";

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

export type WhatsappConnection = {
    integration: Integracao;
    agent: Agente;
    phone: string;
    instance: string;
    state: string;
    connected: boolean;
};

export type SiteConnection = {
    integration: Integracao;
    agent: Agente;
    url: string;
} | null;

export type ChannelData = {
    home: UseHomeData;
    whatsappChannels: WhatsappConnection[];
    sites: SiteConnection[];
    integrations: Array<{ integration: Integracao; agent: Agente }>;
    connectedCount: number;
};

function configText(integration: Integracao, keys: readonly string[]): string {
    const config = integration.configuracao;
    if (!config) return "";
    for (const key of keys) {
        const value = config[key];
        if (typeof value === "string" && value.trim()) return value.trim();
    }
    return "";
}

export function whatsappPhone(integration: Integracao): string {
    return configText(integration, CHANNEL_PHONE_KEYS);
}

export function whatsappInstance(integration: Integracao): string {
    return configText(integration, ["instance", "instancia", "name"]);
}

export function siteUrl(integration: Integracao): string {
    return configText(integration, CHANNEL_URL_KEYS);
}

export function isSiteKind(kind: string): boolean {
    return SITE_KINDS.includes(kind.trim().toLowerCase());
}

export function isWhatsappKind(kind: string): boolean {
    return kind.trim().toLowerCase() === KIND_WHATSAPP;
}

export function isConnected(integration: Integracao): boolean {
    return integration.connection_state === "connected";
}

export function useChannelsData(orgId: string): ChannelData {
    const home = useHomeData(orgId);
    const { data } = home;

    return useMemo(() => {
        const whatsappChannels: WhatsappConnection[] = [];
        const sites: SiteConnection[] = [];
        const integrations: Array<{ integration: Integracao; agent: Agente }> = [];

        for (const agent of data?.agents ?? []) {
            for (const integration of data?.integrations[agent.id] ?? []) {
                integrations.push({ integration, agent });
                if (isWhatsappKind(integration.kind)) {
                    whatsappChannels.push({
                        integration,
                        agent,
                        phone: whatsappPhone(integration),
                        instance: whatsappInstance(integration),
                        state: integration.connection_state,
                        connected: isConnected(integration),
                    });
                } else if (isSiteKind(integration.kind)) {
                    sites.push({
                        integration,
                        agent,
                        url: siteUrl(integration),
                    });
                }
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
    }, [data, home]);
}

export type MatrixOverview = {
    state: MatrixState | null;
    spaces: Espaco[];
    departments: Departamento[];
    loading: boolean;
    error: unknown;
    spacesError: unknown;
    reload: () => void;
};

export function useMatrixOverview(orgId: string): MatrixOverview {
    const [state, setState] = useState<MatrixState | null>(null);
    const [spaces, setSpaces] = useState<Espaco[]>([]);
    const [departments, setDepartments] = useState<Departamento[]>([]);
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
            listStructure("departamento", orgId).then(
                (items) => {
                    if (live) setDepartments(items as Departamento[]);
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
    departments: Departamento[],
    id: string | null | undefined,
): string {
    if (!id) return "";
    return departments.find((department) => department.id === id)?.name ?? "";
}

export function activeDepartments(departments: Departamento[]): Departamento[] {
    return departments.filter((department) => department.status !== "archived");
}
