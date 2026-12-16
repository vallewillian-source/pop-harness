import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listAgents, type Agent } from "../../api/agents";
import {
    getGroup,
    listGroups,
    listItems,
    type KnowledgeGroup,
    type KnowledgeItem,
} from "../../api/knowledge";

export type KnowledgeRow = {
    group: KnowledgeGroup;
    items: KnowledgeItem[];
    agents: Agent[];
    snippets: number;
    warning: string | null;
};

export type StatusFilter = "active" | "inactive" | "archived" | "all";

export type UsageFilter = "all" | "none" | string;

export type LibraryView = "panel" | "table";

export type LibraryFilters = {
    search: string;
    status: StatusFilter;
    usage: UsageFilter;
    snippetFilter: string;
    view: LibraryView;
};

export const EMPTY_FILTERS: LibraryFilters = {
    search: "",
    status: "active",
    usage: "all",
    snippetFilter: "",
    view: "panel",
};

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLocaleLowerCase();
}

export function searchTokens(search: string): string[] {
    return normalize(search)
        .split(/\s+/)
        .filter((token) => token !== "");
}

function groupText(row: KnowledgeRow): string {
    return normalize(`${row.group.name} ${row.group.description}`);
}

function itemText(item: KnowledgeItem): string {
    return normalize(`${item.title} ${item.content} ${item.tags.join(" ")}`);
}

function everyTokenIn(tokens: string[], text: string): boolean {
    return tokens.every((token) => text.includes(token));
}

export function itemMatches(
    row: KnowledgeRow,
    item: KnowledgeItem,
    tokens: string[],
): boolean {
    if (tokens.length === 0) return true;
    const base = groupText(row);
    const own = itemText(item);
    return tokens.every((token) => base.includes(token) || own.includes(token));
}

export function groupMatchesSearch(row: KnowledgeRow, tokens: string[]): boolean {
    if (tokens.length === 0) return true;
    if (everyTokenIn(tokens, groupText(row))) return true;
    return row.items.some((item) => everyTokenIn(tokens, itemText(item)));
}

export function statusVisible(
    status: string,
    filter: StatusFilter,
    advanced: boolean,
): boolean {
    if (filter === "all") return advanced || status !== "archived";
    return status === filter;
}

export function usageMatches(row: KnowledgeRow, usage: UsageFilter): boolean {
    if (usage === "all") return true;
    const linked = row.group.agents ?? [];
    if (usage === "none") return linked.length === 0;
    return linked.includes(usage);
}

export function filterRows(
    rows: KnowledgeRow[],
    filters: LibraryFilters,
    advanced: boolean,
): KnowledgeRow[] {
    const tokens = searchTokens(filters.search);
    return rows.filter(
        (row) =>
            statusVisible(row.group.status, filters.status, advanced) &&
            usageMatches(row, filters.usage) &&
            groupMatchesSearch(row, tokens),
    );
}

export function visibleSnippets(
    row: KnowledgeRow,
    filters: LibraryFilters,
): KnowledgeItem[] {
    const tokens = searchTokens(filters.search);
    const snippetTokens = searchTokens(filters.snippetFilter);
    const sorted = [...row.items].sort(
        (left, right) =>
            left.position - right.position ||
            right.updated_at - left.updated_at,
    );
    return sorted.filter((item) => {
        if (!itemMatches(row, item, tokens)) return false;
        if (snippetTokens.length === 0) return true;
        return everyTokenIn(snippetTokens, itemText(item));
    });
}

export function libraryStats(rows: KnowledgeRow[]): {
    groups: number;
    snippets: number;
} {
    return {
        groups: rows.length,
        snippets: rows.reduce((total, row) => total + row.snippets, 0),
    };
}

export function rowWarning(row: KnowledgeRow): string | null {
    if (row.group.index_warning) return row.group.index_warning;
    const warned = row.items.find(
        (item) => typeof item.index_warning === "string" && item.index_warning !== "",
    );
    return warned?.index_warning ?? null;
}

export function pendingAgentIds(rows: KnowledgeRow[]): string[] {
    const ids = new Set<string>();
    for (const row of rows) {
        if ((row.warning ?? rowWarning(row)) === null) continue;
        for (const agentId of row.group.agents ?? []) ids.add(agentId);
    }
    return [...ids];
}

export function shortId(id: string): string {
    return id.slice(0, 8);
}

export function agentShortName(name: string): string {
    const first = name.trim().split(/\s+/)[0];
    return first === undefined || first === "" ? name : first;
}

export function agentInitials(name: string): string {
    const parts = name.trim().split(/\s+/).filter(Boolean);
    if (parts.length === 0) return "?";
    const first = parts[0]?.[0] ?? "";
    const last = parts.length > 1 ? (parts[parts.length - 1]?.[0] ?? "") : "";
    return `${first}${last}`.toLocaleUpperCase();
}

export type KnowledgeItemKind =
    | "link"
    | "image"
    | "markdown"
    | "text"
    | "pdf"
    | "sheet"
    | "document"
    | "snippet";

const KIND_BY_EXTENSION: Record<string, KnowledgeItemKind> = {
    md: "markdown",
    markdown: "markdown",
    txt: "text",
    text: "text",
    pdf: "pdf",
    png: "image",
    jpg: "image",
    jpeg: "image",
    gif: "image",
    webp: "image",
    svg: "image",
    avif: "image",
    bmp: "image",
    ico: "image",
    csv: "sheet",
    xls: "sheet",
    xlsx: "sheet",
    ods: "sheet",
    doc: "document",
    docx: "document",
    odt: "document",
    rtf: "document",
    ppt: "document",
    pptx: "document",
    pages: "document",
    key: "document",
};

export function knowledgeItemKind(
    item: Pick<KnowledgeItem, "title" | "content">,
): KnowledgeItemKind {
    const title = item.title.trim();
    if (/^(https?:\/\/|www\.)/i.test(title)) return "link";
    const dot = title.lastIndexOf(".");
    if (dot > 0) {
        const extension = title.slice(dot + 1).toLocaleLowerCase();
        const kind = KIND_BY_EXTENSION[extension];
        if (kind !== undefined) return kind;
    }
    const firstLine = item.content
        .split("\n")
        .map((line) => line.trim())
        .find((line) => line !== "");
    if (firstLine !== undefined && /^#{1,6}\s/.test(firstLine)) return "markdown";
    return "snippet";
}

export type KnowledgeLibraryState = {
    rows: KnowledgeRow[];
    agents: Agent[];
    groups: KnowledgeGroup[];
    loading: boolean;
    error: unknown;
    reload: () => void;
    refresh: () => void;
    replaceGroup: (group: KnowledgeGroup) => void;
    removeGroup: (id: string) => void;
    replaceItem: (groupId: string, item: KnowledgeItem) => void;
    removeItem: (groupId: string, itemId: string) => void;
    noteWarning: (groupId: string, warning: string | null) => void;
    clearWarnings: () => void;
};

function detailRows(
    groups: KnowledgeGroup[],
    agents: Agent[],
    items: Record<string, KnowledgeItem[]>,
    warnings: Record<string, string>,
): KnowledgeRow[] {
    return groups.map((group) => {
        const list = items[group.id] ?? [];
        const linked = (group.agents ?? [])
            .map((id) => agents.find((agent) => agent.id === id))
            .filter((agent): agent is Agent => agent !== undefined);
        const base: KnowledgeRow = {
            group,
            items: list,
            agents: linked,
            snippets: list.length,
            warning: null,
        };
        return {
            ...base,
            warning: rowWarning(base) ?? warnings[group.id] ?? null,
        };
    });
}

export function useKnowledgeLibrary(orgId: string): KnowledgeLibraryState {
    const [groups, setGroups] = useState<KnowledgeGroup[]>([]);
    const [agents, setAgents] = useState<Agent[]>([]);
    const [items, setItems] = useState<Record<string, KnowledgeItem[]>>({});
    const [warnings, setWarnings] = useState<Record<string, string>>({});
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<unknown>(null);
    const generation = useRef(0);

    const load = useCallback(
        async (silent: boolean) => {
            const current = generation.current + 1;
            generation.current = current;
            if (!silent) {
                setLoading(true);
                setWarnings({});
            }
            setError(null);
            try {
                const [groupList, agentList] = await Promise.all([
                    listGroups(orgId),
                    listAgents(orgId),
                ]);
                const detailed = await Promise.all(
                    groupList.map(async (group) => {
                        const [full, list] = await Promise.all([
                            getGroup(orgId, group.id).catch(() => group),
                            listItems(orgId, group.id).catch(() => []),
                        ]);
                        return { group: full, items: list } as const;
                    }),
                );
                if (current !== generation.current) return;
                const nextItems: Record<string, KnowledgeItem[]> = {};
                for (const entry of detailed) {
                    nextItems[entry.group.id] = entry.items;
                }
                setGroups(detailed.map((entry) => entry.group));
                setItems(nextItems);
                setAgents(agentList);
                setError(null);
            } catch (failure) {
                if (current !== generation.current) return;
                setError(failure);
            } finally {
                if (current === generation.current) setLoading(false);
            }
        },
        [orgId],
    );

    useEffect(() => {
        void load(false);
    }, [load]);

    const reload = useCallback(() => {
        void load(false);
    }, [load]);

    const refresh = useCallback(() => {
        void load(true);
    }, [load]);

    const noteWarning = useCallback((groupId: string, warning: string | null) => {
        if (warning === null || warning === "") return;
        setWarnings((current) => ({ ...current, [groupId]: warning }));
    }, []);

    const clearWarnings = useCallback(() => {
        setWarnings({});
    }, []);

    const replaceGroup = useCallback(
        (group: KnowledgeGroup) => {
            setGroups((current) => {
                const exists = current.some((entry) => entry.id === group.id);
                return exists
                    ? current.map((entry) => (entry.id === group.id ? group : entry))
                    : [...current, group];
            });
            noteWarning(group.id, group.index_warning ?? null);
        },
        [noteWarning],
    );

    const removeGroup = useCallback((id: string) => {
        setGroups((current) => current.filter((entry) => entry.id !== id));
        setItems((current) => {
            const next = { ...current };
            delete next[id];
            return next;
        });
    }, []);

    const replaceItem = useCallback(
        (groupId: string, item: KnowledgeItem) => {
            setItems((current) => {
                const list = current[groupId] ?? [];
                const exists = list.some((entry) => entry.id === item.id);
                return {
                    ...current,
                    [groupId]: exists
                        ? list.map((entry) => (entry.id === item.id ? item : entry))
                        : [...list, item],
                };
            });
            noteWarning(groupId, item.index_warning ?? null);
        },
        [noteWarning],
    );

    const removeItem = useCallback((groupId: string, itemId: string) => {
        setItems((current) => ({
            ...current,
            [groupId]: (current[groupId] ?? []).filter((entry) => entry.id !== itemId),
        }));
    }, []);

    const rows = useMemo(
        () => detailRows(groups, agents, items, warnings),
        [groups, agents, items, warnings],
    );

    return {
        rows,
        agents,
        groups,
        loading,
        error,
        reload,
        refresh,
        replaceGroup,
        removeGroup,
        replaceItem,
        removeItem,
        noteWarning,
        clearWarnings,
    };
}
