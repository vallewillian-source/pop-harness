import {
    useCallback,
    useEffect,
    useId,
    useMemo,
    useState,
} from "react";
import {
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaConfirmDialog,
    SofaEmptyState,
    SofaErrorState,
    SofaRadio,
    SofaSearchField,
    SofaSkeleton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { ApiError, request } from "../../../api/client";
import {
    createDepartmentInvite,
    listDepartmentInvites,
} from "../../../api/departmentInvites";
import {
    membersPath,
    type MembersPage,
} from "../../../components/inbox/ConversationAssignDialog";
import { useExtensionTeamDepartment } from "../../registry";
import { useUiConfig } from "../../../ui/UiConfigProvider";
import { useSession } from "../../../session/Session";
import { useLocale } from "../../../i18n";
import type { Locale } from "../../../i18n/types";
import { directoryTeam as directoryTeamEnUs } from "../../../i18n/en-US/directoryTeam";
import { directoryTeam as directoryTeamPtBr } from "../../../i18n/pt-BR/directoryTeam";
import "./departmentPeoplePicker.css";

const MANAGER_ROLES = new Set(["manager", "admin", "owner"]);
const ROLE_ORDER = ["viewer", "operator", "manager", "admin", "owner"];
const MEMBER_PAGE_LIMIT = 200;
const MEMBER_PAGE_MAX = 20;
const EMPTY_IDS: ReadonlySet<string> = new Set<string>();

type Person = {
    id: string;
    name: string;
    email: string;
    roles: string[];
};

type LoadState =
    | { kind: "loading" }
    | { kind: "ready"; people: Person[] }
    | { kind: "denied"; message: string }
    | { kind: "error"; message: string };

type Translator = (
    key: keyof typeof directoryTeamEnUs,
    params?: Record<string, string | number>,
) => string;

const catalogs: Record<Locale, Record<keyof typeof directoryTeamEnUs, string>> = {
    "en-US": directoryTeamEnUs,
    "pt-BR": directoryTeamPtBr,
};

function fill(template: string, params?: Record<string, string | number>): string {
    if (params === undefined) return template;
    return template.replace(/\{(\w+)\}/g, (match, name: string) => {
        const value = params[name];
        return value === undefined ? match : String(value);
    });
}

function createTranslator(locale: Locale): Translator {
    return (key, params) => fill(catalogs[locale][key], params);
}

function fold(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase();
}

function readPeople(snapshot: unknown): Person[] {
    const members = (snapshot as { members?: unknown } | null | undefined)?.members;
    if (!Array.isArray(members)) return [];
    const people: Person[] = [];
    const seen = new Set<string>();
    for (const entry of members) {
        if (entry === null || typeof entry !== "object") continue;
        const row = entry as Record<string, unknown>;
        const id = typeof row.id === "string" ? row.id.trim() : "";
        if (id === "" || seen.has(id)) continue;
        const status = typeof row.status === "string" ? row.status.toLowerCase() : "active";
        if (status !== "active") continue;
        const email = typeof row.email === "string" ? row.email.trim() : "";
        const rawName = typeof row.name === "string" ? row.name.trim() : "";
        const name = rawName !== "" ? rawName : email !== "" ? email : id;
        const roles = Array.isArray(row.roles)
            ? row.roles.filter((role): role is string => typeof role === "string" && role !== "")
            : [];
        seen.add(id);
        people.push({ id, name, email, roles });
    }
    return people;
}

function orderedRoles(roles: string[]): string[] {
    return [...roles].sort((left, right) => roleRank(left) - roleRank(right));
}

function roleRank(role: string): number {
    const index = ROLE_ORDER.indexOf(role.toLowerCase());
    return index === -1 ? ROLE_ORDER.length : index;
}

function roleTier(role: string): "strong" | "default" | "quiet" {
    const normalized = role.toLowerCase();
    if (normalized === "owner" || normalized === "admin") return "strong";
    if (normalized === "viewer") return "quiet";
    return "default";
}

function actorIdOf(person: Person): string {
    return person.id.startsWith("user:") ? person.id : `user:${person.id}`;
}

async function loadDepartmentMembers(
    orgId: string,
    departmentId: string,
): Promise<Set<string>> {
    const found = new Set<string>();
    let cursor: string | null = null;
    for (let page = 0; page < MEMBER_PAGE_MAX; page += 1) {
        const suffix: string =
            cursor === null ? "" : `&cursor=${encodeURIComponent(cursor)}`;
        const response: MembersPage = await request<MembersPage>(
            `${membersPath(orgId)}?limit=${MEMBER_PAGE_LIMIT}${suffix}`,
        );
        for (const group of response.items ?? []) {
            if (group.department_id !== departmentId) continue;
            for (const actor of group.actor_ids ?? []) found.add(actor);
        }
        cursor = response.next_cursor ?? null;
        if (cursor === null) break;
    }
    return found;
}

function describeFailure(failure: unknown, translate: Translator): string {
    if (failure instanceof ApiError) return failure.message;
    if (failure instanceof Error && failure.message !== "") return failure.message;
    return translate("unexpectedError");
}

export function DepartmentPeoplePicker() {
    const config = useUiConfig();
    const { session } = useSession();
    const team = useExtensionTeamDepartment();
    const locale = useLocale();
    const translate = useMemo(() => createTranslator(locale), [locale]);
    const groupName = useId();

    const [query, setQuery] = useState("");
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [state, setState] = useState<LoadState>({ kind: "loading" });
    const [memberIds, setMemberIds] = useState<ReadonlySet<string>>(EMPTY_IDS);
    const [invitedIds, setInvitedIds] = useState<ReadonlySet<string>>(EMPTY_IDS);
    const [reloadToken, setReloadToken] = useState(0);
    const [confirmOpen, setConfirmOpen] = useState(false);
    const [busy, setBusy] = useState(false);
    const [notice, setNotice] = useState<string | null>(null);
    const [inviteError, setInviteError] = useState<string | null>(null);

    const orgId = team?.orgId ?? "";
    const department = team?.department ?? null;
    const departmentId = department?.id ?? "";
    const manager =
        session?.kind === "token" || MANAGER_ROLES.has(session?.role ?? "");
    const enabled =
        config.pop_auth === true && team !== null && department !== null && manager;

    const reload = useCallback(() => setReloadToken((current) => current + 1), []);

    useEffect(() => {
        setQuery("");
        setSelectedId(null);
        setNotice(null);
        setInviteError(null);
        setConfirmOpen(false);
        setMemberIds(EMPTY_IDS);
        setInvitedIds(EMPTY_IDS);
        setState({ kind: "loading" });
    }, [orgId, departmentId]);

    useEffect(() => {
        if (!enabled) return;
        let active = true;
        setState({ kind: "loading" });
        void (async () => {
            try {
                const snapshot = await request<unknown>("/v1/directory/members");
                if (!active) return;
                const people = readPeople(snapshot);
                let members: Set<string>;
                let pending: Set<string>;
                try {
                    members = await loadDepartmentMembers(orgId, departmentId);
                    if (!active) return;
                    const invites = await listDepartmentInvites(orgId, departmentId);
                    pending = new Set(invites.map((invite) => invite.actor_id));
                } catch (failure) {
                    if (!active) return;
                    setState({
                        kind: "error",
                        message: describeFailure(failure, translate),
                    });
                    return;
                }
                if (!active) return;
                setMemberIds(members);
                setInvitedIds(pending);
                setState({ kind: "ready", people });
            } catch (failure) {
                if (!active) return;
                if (failure instanceof ApiError && failure.status === 403) {
                    setState({
                        kind: "denied",
                        message: translate("directoryDeniedBody"),
                    });
                    return;
                }
                setState({
                    kind: "error",
                    message: describeFailure(failure, translate),
                });
            }
        })();
        return () => {
            active = false;
        };
    }, [enabled, orgId, departmentId, reloadToken, translate]);

    const filtered = useMemo(() => {
        if (state.kind !== "ready") return [];
        const needle = fold(query.trim());
        if (needle === "") return state.people;
        return state.people.filter(
            (person) =>
                fold(person.name).includes(needle) ||
                fold(person.email).includes(needle),
        );
    }, [state, query]);

    const selected =
        state.kind === "ready"
            ? (state.people.find((person) => person.id === selectedId) ?? null)
            : null;
    const target =
        selected !== null &&
        filtered.some((person) => person.id === selected.id)
            ? selected
            : null;

    async function invite() {
        if (selected === null || department === null || busy) return;
        const actorId = actorIdOf(selected);
        const name = selected.name;
        setBusy(true);
        setInviteError(null);
        setNotice(null);
        try {
            await createDepartmentInvite(orgId, department.id, actorId);
            setInvitedIds((current) => {
                const next = new Set(current);
                next.add(actorId);
                return next;
            });
            setSelectedId(null);
            setConfirmOpen(false);
            setNotice(translate("successBody", { name }));
        } catch (failure) {
            setConfirmOpen(false);
            setInviteError(describeFailure(failure, translate));
        } finally {
            setBusy(false);
        }
    }

    if (config.pop_auth !== true) return null;
    if (team === null || department === null) return null;

    if (!manager) {
        return (
            <section className="poph-team-picker" aria-label={translate("deniedTitle")}>
                <SofaEmptyState
                    title={translate("deniedTitle")}
                    description={translate("deniedBody")}
                />
            </section>
        );
    }

    return (
        <section className="poph-team-picker" aria-label={translate("sectionTitle")}>
            <h3 className="poph-team-form__title">{translate("sectionTitle")}</h3>
            <p className="poph-team-picker__hint">{translate("sectionHint")}</p>

            {notice !== null && (
                <SofaBanner
                    tone="success"
                    title={translate("successTitle")}
                    dismissLabel={translate("close")}
                    onDismiss={() => setNotice(null)}
                >
                    {notice}
                </SofaBanner>
            )}

            {inviteError !== null && (
                <SofaBanner
                    tone="danger"
                    title={translate("inviteErrorTitle")}
                    action={
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            disabled={target === null || busy}
                            onClick={() => setConfirmOpen(true)}
                        >
                            {translate("errorRetry")}
                        </SofaButton>
                    }
                >
                    {inviteError}
                </SofaBanner>
            )}

            {state.kind === "loading" && (
                <div
                    className="poph-team-picker__loading"
                    aria-busy="true"
                    aria-label={translate("loading")}
                >
                    <SofaSkeleton lines={3} />
                </div>
            )}

            {state.kind === "denied" && (
                <SofaErrorState
                    title={translate("directoryDeniedTitle")}
                    description={state.message}
                    retry={{ label: translate("errorRetry"), onClick: reload }}
                />
            )}

            {state.kind === "error" && (
                <SofaErrorState
                    title={translate("errorTitle")}
                    description={state.message}
                    retry={{ label: translate("errorRetry"), onClick: reload }}
                />
            )}

            {state.kind === "ready" && state.people.length === 0 && (
                <SofaEmptyState
                    title={translate("emptyTitle")}
                    description={translate("emptyBody")}
                />
            )}

            {state.kind === "ready" && state.people.length > 0 && (
                <>
                    <SofaSearchField
                        label={translate("searchLabel")}
                        placeholder={translate("searchPlaceholder")}
                        clearLabel={translate("clearSearch")}
                        size="md"
                        value={query}
                        onValueChange={setQuery}
                        disabled={busy}
                    />
                    <fieldset className="poph-team-picker__group">
                        <legend className="poph-team-picker__group-label">
                            {translate("listLabel")}
                            <span className="poph-team-picker__count">
                                {translate("count", {
                                    shown: filtered.length,
                                    total: state.people.length,
                                })}
                            </span>
                        </legend>
                        {filtered.length === 0 ? (
                            <SofaEmptyState
                                title={translate("searchEmptyTitle")}
                                description={translate("searchEmptyBody")}
                                action={
                                    <SofaButton
                                        variant="subtle"
                                        onClick={() => setQuery("")}
                                    >
                                        {translate("clearSearch")}
                                    </SofaButton>
                                }
                            />
                        ) : (
                            <ul className="poph-team-picker__list">
                                {filtered.map((person) => {
                                    const actorId = actorIdOf(person);
                                    const reason = memberIds.has(actorId)
                                        ? translate("memberReason")
                                        : invitedIds.has(actorId)
                                          ? translate("invitedReason")
                                          : null;
                                    const roles = orderedRoles(person.roles);
                                    return (
                                        <li key={person.id}>
                                            <SofaRadio
                                                className="poph-team-picker__option"
                                                name={groupName}
                                                value={person.id}
                                                checked={selectedId === person.id}
                                                disabled={busy || reason !== null}
                                                onChange={() =>
                                                    setSelectedId(person.id)
                                                }
                                                label={
                                                    <span className="poph-team-picker__person">
                                                        <SofaAvatar
                                                            name={person.name}
                                                            size={28}
                                                        />
                                                        <span className="poph-team-picker__texts">
                                                            <span className="poph-team-picker__name">
                                                                {person.name}
                                                            </span>
                                                            {person.email !== "" && (
                                                                <span className="poph-team-picker__email">
                                                                    {person.email}
                                                                </span>
                                                            )}
                                                        </span>
                                                        {roles.length > 0 && (
                                                            <span className="poph-team-picker__roles">
                                                                {roles.map((role) => (
                                                                    <SofaTag
                                                                        key={role}
                                                                        tier={roleTier(role)}
                                                                    >
                                                                        {role.toUpperCase()}
                                                                    </SofaTag>
                                                                ))}
                                                            </span>
                                                        )}
                                                        {reason !== null && (
                                                            <span className="poph-team-picker__reason">
                                                                {reason}
                                                            </span>
                                                        )}
                                                    </span>
                                                }
                                            />
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                    </fieldset>
                </>
            )}

            {state.kind === "ready" && filtered.length > 0 && (
                <div className="poph-team-picker__footer">
                    <SofaButton
                        variant="primary"
                        loading={busy}
                        disabled={target === null || busy}
                        onClick={() => setConfirmOpen(true)}
                    >
                        {translate("invite")}
                    </SofaButton>
                </div>
            )}

            <SofaConfirmDialog
                open={confirmOpen && target !== null}
                onOpenChange={(open) => {
                    if (!busy) setConfirmOpen(open);
                }}
                title={translate("confirmTitle", { name: target?.name ?? "" })}
                description={translate("confirmBody")}
                confirmLabel={translate("confirm")}
                cancelLabel={translate("cancel")}
                closeLabel={translate("close")}
                loading={busy}
                onConfirm={() => void invite()}
            />
        </section>
    );
}
