import { useCallback, useEffect, useRef, useState } from "react";
import { listAgents, type Agente } from "../../api/agents";
import { listStructure, type Departamento } from "../../api/structure";

export type TeamStatusFilter = "all" | "active" | "inactive" | "archived";

export type TeamFilters = {
    search: string;
    status: TeamStatusFilter;
};

export type DepartmentRoles = {
    isDefault: boolean;
    isHandoff: boolean;
};

export type DepartmentRow = {
    department: Departamento;
    agents: Agente[];
    defaultAgents: Agente[];
    handoffAgents: Agente[];
};

export type TeamData = {
    departments: Departamento[];
    agents: Agente[] | null;
    loading: boolean;
    error: string | null;
    agentsError: boolean;
    reload: (silent?: boolean) => Promise<void>;
    applyDepartment: (department: Departamento) => void;
    removeDepartment: (id: string) => void;
};

export function emptyTeamFilters(advanced: boolean): TeamFilters {
    return { search: "", status: advanced ? "all" : "active" };
}

export function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLocaleLowerCase();
}

export function shortId(id: string): string {
    return id.length <= 13 ? id : `${id.slice(0, 8)}…${id.slice(-4)}`;
}

export function statusLabelKey(
    status: string,
): "team.statusActive" | "team.statusInactive" | "team.statusArchived" {
    if (status === "inactive") return "team.statusInactive";
    if (status === "archived") return "team.statusArchived";
    return "team.statusActive";
}

export function statusTone(status: string): "success" | "muted" {
    return status === "active" ? "success" : "muted";
}

export function departmentRoles(
    agent: Agente,
    departmentId: string,
): DepartmentRoles {
    return {
        isDefault: agent.default_department_id === departmentId,
        isHandoff: agent.human_handoff_department_id === departmentId,
    };
}

export function departmentAgents(
    agents: Agente[],
    departmentId: string,
): Agente[] {
    return agents.filter((agent) => {
        const roles = departmentRoles(agent, departmentId);
        return roles.isDefault || roles.isHandoff;
    });
}

export function buildDepartmentRows(
    departments: Departamento[],
    agents: Agente[] | null,
): DepartmentRow[] {
    return departments.map((department) => {
        const users = agents === null ? [] : departmentAgents(agents, department.id);
        return {
            department,
            agents: users,
            defaultAgents: users.filter(
                (agent) => departmentRoles(agent, department.id).isDefault,
            ),
            handoffAgents: users.filter(
                (agent) => departmentRoles(agent, department.id).isHandoff,
            ),
        };
    });
}

export function departmentMatchesSearch(
    department: Departamento,
    agents: Agente[],
    search: string,
): boolean {
    if (search.trim() === "") return true;
    const target = normalize(
        [
            department.name,
            department.description,
            ...agents.map((agent) => agent.name),
        ].join(" "),
    );
    return target.includes(normalize(search.trim()));
}

const STATUS_ORDER: Record<string, number> = {
    active: 0,
    inactive: 1,
    archived: 2,
};

export function sortDepartments(departments: Departamento[]): Departamento[] {
    return [...departments].sort((left, right) => {
        const rank = (STATUS_ORDER[left.status] ?? 3) - (STATUS_ORDER[right.status] ?? 3);
        if (rank !== 0) return rank;
        return left.name.localeCompare(right.name);
    });
}

export function visibleDepartments(
    departments: Departamento[],
    agents: Agente[] | null,
    filters: TeamFilters,
    advanced: boolean,
): Departamento[] {
    return sortDepartments(departments).filter((department) => {
        if (!advanced && department.status === "archived") return false;
        if (filters.status !== "all" && department.status !== filters.status) {
            return false;
        }
        return departmentMatchesSearch(
            department,
            agents === null ? [] : departmentAgents(agents, department.id),
            filters.search,
        );
    });
}

export type TeamCounts = {
    shown: number;
    total: number;
    active: boolean;
};

export function departmentCounts(
    departments: Departamento[],
    filtered: Departamento[],
    filters: TeamFilters,
): TeamCounts {
    const total =
        filters.status === "all"
            ? departments.length
            : departments.filter((department) => department.status === filters.status)
                  .length;
    return {
        shown: filtered.length,
        total,
        active: filters.status === "active",
    };
}

export function useTeamData(orgId: string): TeamData {
    const [departments, setDepartments] = useState<Departamento[]>([]);
    const [agents, setAgents] = useState<Agente[] | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [agentsError, setAgentsError] = useState(false);
    const generation = useRef(0);

    const loadAgents = useCallback(async () => {
        try {
            const loaded = await listAgents(orgId);
            setAgents(loaded);
            setAgentsError(false);
        } catch {
            setAgents(null);
            setAgentsError(true);
        }
    }, [orgId]);

    const reload = useCallback(
        async (silent = false) => {
            const current = generation.current + 1;
            generation.current = current;
            if (!silent) setLoading(true);
            setError(null);
            try {
                const loaded = await listStructure("departamento", orgId);
                if (generation.current !== current) return;
                setDepartments(loaded);
            } catch (failure) {
                if (generation.current !== current) return;
                setError(
                    failure instanceof Error && failure.message !== ""
                        ? failure.message
                        : "load failed",
                );
            } finally {
                if (generation.current === current) setLoading(false);
            }
            void loadAgents();
        },
        [orgId, loadAgents],
    );

    useEffect(() => {
        setDepartments([]);
        setAgents(null);
        setAgentsError(false);
        void reload();
    }, [reload]);

    const applyDepartment = useCallback((department: Departamento) => {
        setDepartments((current) => {
            const exists = current.some((item) => item.id === department.id);
            return exists
                ? current.map((item) =>
                      item.id === department.id ? department : item,
                  )
                : [...current, department];
        });
    }, []);

    const removeDepartment = useCallback((id: string) => {
        setDepartments((current) => current.filter((item) => item.id !== id));
    }, []);

    return {
        departments,
        agents,
        loading,
        error,
        agentsError,
        reload,
        applyDepartment,
        removeDepartment,
    };
}
