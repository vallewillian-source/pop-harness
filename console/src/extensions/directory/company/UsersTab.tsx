import { createColumnHelper } from "@tanstack/react-table";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
    IconMoreHorizontal,
    IconPencil,
    IconPhone,
    IconPlus,
    IconRefresh,
    IconTrash,
    IconUsers,
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaCheckbox,
    SofaCountChip,
    SofaEmptyState,
    SofaErrorState,
    SofaField,
    SofaIconButton,
    SofaInput,
    SofaMenu,
    SofaModal,
    SofaPermissionDenied,
    SofaSelect,
    SofaSkeleton,
    SofaStatusIndicator,
    SofaTable,
    SofaTag,
    type SofaFieldControlProps,
    type SofaStatusTone,
    type SofaTagTier,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import { listOrgIntegrations } from "../../../api/integrations";
import { MemberChannelsDialog } from "../../../components/channels/MemberChannelsDialog";
import { DepartmentAvatar } from "../../../components/departments/DepartmentAvatar";
import { memberOwnerActorId } from "../../../components/shell/homeData";
import { IconGlobe } from "../../../components/shell/icons";
import { useI18n, useLocale } from "../../../i18n";
import type { Locale } from "../../../i18n/types";
import { directoryCompany as enUS } from "../../../i18n/en-US/directoryCompany";
import { directoryCompany as ptBR } from "../../../i18n/pt-BR/directoryCompany";
import type { DirectoryCompanyKey } from "../../../i18n/en-US/directoryCompany";
import { useSession } from "../../../session/Session";
import {
    DIRECTORY_ROLES,
    actorIdForMember,
    getDepartmentDirectory,
    getDirectory,
    getDirectoryCleanup,
    grantableDirectoryRoles,
    highestDirectoryRole,
    inviteDirectoryMember,
    isDirectoryRole,
    joinDirectoryPeople,
    removeDirectoryMember,
    replaceDepartmentMembers,
    updateDirectoryRoles,
    type DepartmentDirectory,
    type DirectoryInvitation,
    type DirectoryMember,
    type DirectoryPerson,
    type DirectoryRole,
    type DirectorySnapshot,
} from "./api";

export const DIRECTORY_USERS_TAB_ID = "users";

const DICTIONARIES: Record<
    Locale,
    Record<DirectoryCompanyKey, string>
> = {
    "en-US": enUS,
    "pt-BR": ptBR,
};

const DAY = 86_400_000;
const HOUR = 3_600_000;
const CLEANUP_POLL_MS = 3_000;
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

function teamConnectPath(orgId: string, actorId: string): string {
    const params = new URLSearchParams();
    params.set("owner", actorId);
    params.set("novo", "1");
    params.set("from", "team");
    return `/orgs/${encodeURIComponent(orgId)}/channels/whatsapp/connect?${params.toString()}`;
}

type SessionUser = {
    id: string;
    organizations: { org_id: string; roles: string[] }[];
};

type InviteRow = {
    invitation: DirectoryInvitation;
    expired: boolean;
};

type CleanupEntry = {
    cleanupId: string;
    name: string;
    status: "pending" | "complete";
    checking: boolean;
    error: boolean;
};

const personColumn = createColumnHelper<DirectoryPerson>();
const inviteColumn = createColumnHelper<InviteRow>();

function interpolate(
    template: string,
    params?: Record<string, string | number>,
): string {
    if (params === undefined) return template;
    return template.replace(/\{(\w+)\}/g, (match, name: string) => {
        const value = params[name];
        return value === undefined ? match : String(value);
    });
}

export function directoryUsersTabLabel(locale: Locale): string {
    return DICTIONARIES[locale].tabLabel;
}

function useDirectoryText() {
    const locale = useLocale();
    const dictionary = DICTIONARIES[locale];
    return useCallback(
        (key: DirectoryCompanyKey, params?: Record<string, string | number>) =>
            interpolate(dictionary[key], params),
        [dictionary],
    );
}

function useIsMobile(): boolean {
    const supported =
        typeof window !== "undefined" && typeof window.matchMedia === "function";
    const [mobile, setMobile] = useState(
        () => supported && window.matchMedia("(max-width: 780px)").matches,
    );
    useEffect(() => {
        if (!supported) return;
        const query = window.matchMedia("(max-width: 780px)");
        const sync = () => setMobile(query.matches);
        sync();
        query.addEventListener("change", sync);
        return () => query.removeEventListener("change", sync);
    }, [supported]);
    return mobile;
}

function rolesForOrganization(
    user: SessionUser | null | undefined,
    orgId: string,
    orgs: readonly { id: string; external_tenant_id?: string | null }[],
): string[] {
    if (user === null || user === undefined) return [];
    const tenant =
        orgs.find((candidate) => candidate.id === orgId)?.external_tenant_id ?? "";
    const organization = user.organizations.find(
        (candidate) =>
            candidate.org_id === orgId ||
            (tenant !== "" && candidate.org_id === tenant),
    );
    return organization?.roles ?? [];
}

const ROLE_LABEL_KEYS: Record<DirectoryRole, DirectoryCompanyKey> = {
    viewer: "roleViewer",
    operator: "roleOperator",
    manager: "roleManager",
    admin: "roleAdmin",
    owner: "roleOwner",
};

function sameSelection(left: readonly string[], right: readonly string[]): boolean {
    if (left.length !== right.length) return false;
    const sortedLeft = [...left].sort();
    const sortedRight = [...right].sort();
    return sortedLeft.every((value, index) => value === sortedRight[index]);
}

function roleTier(role: string): SofaTagTier {
    if (role === "owner" || role === "admin") return "strong";
    if (role === "manager" || role === "operator") return "default";
    return "quiet";
}

function invitationExpired(invitation: DirectoryInvitation): boolean {
    if (invitation.status !== "pending") return true;
    const expires = Date.parse(invitation.expires_at);
    return Number.isFinite(expires) && expires <= Date.now();
}

function relativeExpiry(
    value: string,
    t: (key: DirectoryCompanyKey, params?: Record<string, string | number>) => string,
): string {
    const expires = Date.parse(value);
    if (!Number.isFinite(expires)) return "";
    const difference = expires - Date.now();
    const magnitude = Math.abs(difference);
    if (difference > 0) {
        if (magnitude >= DAY) {
            const days = Math.ceil(magnitude / DAY);
            return days <= 1
                ? t("expiresInOneDay")
                : t("expiresInDays", { days });
        }
        if (magnitude >= HOUR) {
            const hours = Math.ceil(magnitude / HOUR);
            return hours <= 1
                ? t("expiresInOneHour")
                : t("expiresInHours", { hours });
        }
        return t("expiresInMinutes", {
            minutes: Math.max(1, Math.ceil(magnitude / 60_000)),
        });
    }
    if (magnitude >= DAY) {
        const days = Math.ceil(magnitude / DAY);
        return days <= 1
            ? t("expiredOneDayAgo")
            : t("expiredDaysAgo", { days });
    }
    return t("expiredHoursAgo", {
        hours: Math.max(1, Math.ceil(magnitude / HOUR)),
    });
}

function deliveryState(
    invitation: DirectoryInvitation,
    expired: boolean,
    t: (key: DirectoryCompanyKey) => string,
): { tone: SofaStatusTone; label: string } {
    if (expired) return { tone: "muted", label: t("statusExpired") };
    if (invitation.delivery === "delivered") {
        return { tone: "success", label: t("deliveryDelivered") };
    }
    return { tone: "danger", label: t("deliveryFailed") };
}

function controlProps(control: SofaFieldControlProps) {
    const { id, describedBy, invalid, required } = control;
    return { id, "aria-describedby": describedBy, invalid, required };
}

function errorText(
    failure: unknown,
    fallback: string,
): string {
    return failure instanceof ApiError && failure.message !== ""
        ? failure.message
        : fallback;
}

function errorCode(failure: unknown): string {
    return failure instanceof ApiError ? failure.code : "";
}

export function UsersTab() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { session } = useSession();
    const t = useDirectoryText();
    const { translate: tr } = useI18n();

    function roleLabel(role: string): string {
        return isDirectoryRole(role) ? t(ROLE_LABEL_KEYS[role]) : role;
    }
    const mobile = useIsMobile();

    const user = (session?.user ?? null) as SessionUser | null;
    const viewerId = user?.id ?? "";
    const actorRoles = useMemo(
        () => rolesForOrganization(user, orgId, session?.orgs ?? []),
        [orgId, session?.orgs, user],
    );
    const actorHighest = highestDirectoryRole(actorRoles);
    const grantable = useMemo(
        () => grantableDirectoryRoles(actorRoles),
        [actorRoles],
    );
    const allowed = grantable.length > 0;

    const [snapshot, setSnapshot] = useState<DirectorySnapshot | null>(null);
    const [directory, setDirectory] = useState<DepartmentDirectory | null>(null);
    const [partialFailure, setPartialFailure] = useState(false);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [failureNotice, setFailureNotice] = useState<string | null>(null);

    const load = useCallback(
        async (silent = false) => {
            if (!allowed) {
                setLoading(false);
                return;
            }
            if (!silent) setLoading(true);
            setError(null);
            const [people, departments] = await Promise.allSettled([
                getDirectory(),
                getDepartmentDirectory(orgId),
            ]);
            if (people.status === "fulfilled") {
                setSnapshot(people.value);
            } else {
                setError(errorText(people.reason, t("loadErrorBody")));
            }
            if (departments.status === "fulfilled") {
                setDirectory(departments.value);
                setPartialFailure(false);
            } else {
                setPartialFailure(true);
            }
            setLoading(false);
        },
        [allowed, orgId, t],
    );

    useEffect(() => {
        void load();
    }, [load]);

    const people = useMemo(
        () =>
            snapshot === null
                ? []
                : joinDirectoryPeople(
                      snapshot,
                      partialFailure && directory === null ? null : directory,
                  ),
        [directory, partialFailure, snapshot],
    );

    const ownerCount = people.filter((person) =>
        person.member.roles.includes("owner"),
    ).length;

    const invitations = snapshot?.invitations ?? [];
    const inviteRows = useMemo<InviteRow[]>(
        () =>
            invitations.map((invitation) => ({
                invitation,
                expired: invitationExpired(invitation),
            })),
        [invitations],
    );
    const pendingInvites = inviteRows.filter((row) => !row.expired).length;

    const [inviteOpen, setInviteOpen] = useState(false);
    const [inviteEmail, setInviteEmail] = useState("");
    const [inviteRole, setInviteRole] = useState<DirectoryRole>(
        grantable[0] ?? "viewer",
    );
    const [inviteEmailError, setInviteEmailError] = useState<string | undefined>();
    const [inviteError, setInviteError] = useState<string | null>(null);
    const [inviting, setInviting] = useState(false);
    const [resending, setResending] = useState<string | null>(null);

    const [editing, setEditing] = useState<DirectoryPerson | null>(null);
    const [selectedRoles, setSelectedRoles] = useState<DirectoryRole[]>([]);
    const [selectedDepartmentIds, setSelectedDepartmentIds] = useState<string[]>(
        [],
    );
    const [editorBaseline, setEditorBaseline] = useState<{
        roles: DirectoryRole[];
        departmentIds: string[];
    } | null>(null);
    const [rolesError, setRolesError] = useState<string | null>(null);
    const [rolesStale, setRolesStale] = useState(false);
    const [savingRoles, setSavingRoles] = useState(false);

    const [removal, setRemoval] = useState<DirectoryPerson | null>(null);
    const [removeName, setRemoveName] = useState("");
    const [removeError, setRemoveError] = useState<string | null>(null);
    const [removing, setRemoving] = useState(false);

    const [cleanups, setCleanups] = useState<CleanupEntry[]>([]);
    const [channelsTarget, setChannelsTarget] = useState<DirectoryPerson | null>(null);
    const [ownedCounts, setOwnedCounts] = useState<Record<string, number>>({});
    const [ownedRevision, setOwnedRevision] = useState(0);
    const refreshOwnedCounts = useCallback(() => {
        setOwnedRevision((value) => value + 1);
    }, []);

    useEffect(() => {
        if (!allowed) {
            setOwnedCounts({});
            return;
        }
        let active = true;
        listOrgIntegrations(orgId)
            .then((items) => {
                if (!active) return;
                const counts: Record<string, number> = {};
                for (const item of items) {
                    const actorId = memberOwnerActorId(item);
                    if (actorId === null) continue;
                    counts[actorId] = (counts[actorId] ?? 0) + 1;
                }
                setOwnedCounts(counts);
            })
            .catch(() => {
                if (active) setOwnedCounts({});
            });
        return () => {
            active = false;
        };
    }, [allowed, orgId, ownedRevision]);

    function openInvite(prefill?: {
        email?: string;
        role?: DirectoryRole;
    }) {
        const role =
            prefill?.role !== undefined && grantable.includes(prefill.role)
                ? prefill.role
                : (grantable[0] ?? "viewer");
        setInviteEmail(prefill?.email ?? "");
        setInviteRole(role);
        setInviteEmailError(undefined);
        setInviteError(null);
        setInviteOpen(true);
    }

    function closeInvite() {
        if (inviting) return;
        setInviteOpen(false);
    }

    async function submitInvite() {
        if (inviting) return;
        const email = inviteEmail.trim();
        if (email === "") {
            setInviteEmailError(t("inviteEmailRequired"));
            return;
        }
        if (!EMAIL.test(email)) {
            setInviteEmailError(t("inviteEmailInvalid"));
            return;
        }
        const normalized = email.toLowerCase();
        const existingMember = snapshot?.members.find(
            (member) => member.email.toLowerCase() === normalized,
        );
        if (existingMember !== undefined) {
            setInviteEmailError(t("inviteDuplicateMember"));
            return;
        }
        const pending = inviteRows.find(
            (row) =>
                !row.expired &&
                row.invitation.email.toLowerCase() === normalized,
        );
        if (pending !== undefined) {
            setInviteEmailError(t("inviteDuplicatePending"));
            return;
        }
        setInviteEmailError(undefined);
        setInviteError(null);
        setInviting(true);
        try {
            await inviteDirectoryMember(email, inviteRole);
            setInviteOpen(false);
            setNotice(t("inviteSent", { email }));
            await load(true);
        } catch (failure) {
            const code = errorCode(failure);
            if (
                code === "email_taken" ||
                code === "conflict" ||
                (failure instanceof ApiError && failure.status === 409)
            ) {
                setInviteEmailError(t("inviteDuplicateMember"));
            } else if (code === "mail_failed" || failure instanceof ApiError && failure.status === 502) {
                setInviteError(t("inviteDeliveryFailed"));
                await load(true);
            } else {
                setInviteError(errorText(failure, t("inviteFailed")));
            }
        } finally {
            setInviting(false);
        }
    }

    async function resend(invitation: DirectoryInvitation) {
        if (resending !== null) return;
        const role = isDirectoryRole(invitation.role) ? invitation.role : "viewer";
        setResending(invitation.id);
        setFailureNotice(null);
        try {
            await inviteDirectoryMember(invitation.email, role);
            setNotice(t("resendSent", { email: invitation.email }));
            await load(true);
        } catch (failure) {
            setFailureNotice(errorText(failure, t("inviteFailed")));
        } finally {
            setResending(null);
        }
    }

    function canManage(member: DirectoryMember): boolean {
        if (actorHighest === "owner") return true;
        const target = highestDirectoryRole(member.roles);
        return target !== null && grantable.includes(target);
    }

    function removalReason(person: DirectoryPerson): string | null {
        if (person.member.id === viewerId) return t("editorSelf");
        if (!canManage(person.member)) {
            const target = highestDirectoryRole(person.member.roles);
            return t("editorAuthority", {
                role: roleLabel(target ?? "admin"),
            });
        }
        if (
            person.member.roles.includes("owner") &&
            ownerCount <= 1
        ) {
            return t("editorLastOwner");
        }
        return null;
    }

    function openEditor(person: DirectoryPerson) {
        setEditing(person);
        setSelectedRoles(person.member.roles.filter(isDirectoryRole));
        setSelectedDepartmentIds(person.departments.map((department) => department.id));
        setEditorBaseline({
            roles: person.member.roles.filter(isDirectoryRole),
            departmentIds: person.departments.map((department) => department.id),
        });
        setRolesError(null);
        setRolesStale(false);
    }

    function closeEditor() {
        if (savingRoles) return;
        setEditing(null);
        setEditorBaseline(null);
        setRolesError(null);
        setRolesStale(false);
    }

    function openRemoval(person: DirectoryPerson) {
        if (removalReason(person) !== null) return;
        setRemoval(person);
        setRemoveName("");
        setRemoveError(null);
    }

    function closeRemoval() {
        if (removing) return;
        setRemoval(null);
        setRemoveName("");
        setRemoveError(null);
    }

    function editRoleReason(role: DirectoryRole): string | undefined {
        if (editing === null) return undefined;
        if (
            role === "owner" &&
            editing.member.roles.includes("owner") &&
            ownerCount <= 1
        ) {
            return t("editorLastOwner");
        }
        if (editing.member.id === viewerId) return t("editorSelf");
        const target = highestDirectoryRole(editing.member.roles);
        if (!canManage(editing.member)) {
            return t("editorAuthority", {
                role: roleLabel(target ?? "admin"),
            });
        }
        if (!grantable.includes(role)) {
            return t("editorAuthority", { role: roleLabel(role) });
        }
        return undefined;
    }

    function toggleRole(role: DirectoryRole, checked: boolean) {
        setSelectedRoles((current) =>
            checked
                ? [...current, role]
                : current.filter((candidate) => candidate !== role),
        );
    }

    function toggleDepartment(departmentId: string, checked: boolean) {
        setSelectedDepartmentIds((current) =>
            checked
                ? [...current, departmentId]
                : current.filter((candidate) => candidate !== departmentId),
        );
    }

    async function resyncEditor(memberId: string): Promise<void> {
        const [freshSnapshot, freshDirectory] = await Promise.all([
            getDirectory(),
            getDepartmentDirectory(orgId),
        ]);
        setSnapshot(freshSnapshot);
        setDirectory(freshDirectory);
        setPartialFailure(false);
        const person = joinDirectoryPeople(freshSnapshot, freshDirectory).find(
            (candidate) => candidate.member.id === memberId,
        );
        if (person === undefined) {
            setEditing(null);
            return;
        }
        setEditing(person);
        setSelectedRoles(person.member.roles.filter(isDirectoryRole));
        setSelectedDepartmentIds(person.departments.map((department) => department.id));
        setEditorBaseline({
            roles: person.member.roles.filter(isDirectoryRole),
            departmentIds: person.departments.map((department) => department.id),
        });
    }

    async function saveEditor() {
        if (editing === null || savingRoles) return;
        const originalRoles =
            editorBaseline?.roles ??
            editing.member.roles.filter(isDirectoryRole);
        const rolesChanged = !sameSelection(selectedRoles, originalRoles);
        const originalDepartmentIds =
            editorBaseline?.departmentIds ??
            editing.departments.map((department) => department.id);
        const departmentsChanged = !sameSelection(
            selectedDepartmentIds,
            originalDepartmentIds,
        );
        if (!rolesChanged && !departmentsChanged) return;
        if (rolesChanged) {
            if (editing.member.id === viewerId) {
                setRolesError(t("editorSelf"));
                return;
            }
            if (!canManage(editing.member)) {
                const target = highestDirectoryRole(editing.member.roles);
                setRolesError(
                    t("editorAuthority", {
                        role: roleLabel(target ?? "admin"),
                    }),
                );
                return;
            }
            if (selectedRoles.length === 0) {
                setRolesError(t("editorNoRoles"));
                return;
            }
        }
        setSavingRoles(true);
        setRolesError(null);
        setRolesStale(false);
        let rolesSaved = false;
        try {
            if (rolesChanged) {
                await updateDirectoryRoles(
                    editing.member.id,
                    selectedRoles,
                    editing.member.version,
                );
                rolesSaved = true;
            }
            if (departmentsChanged && directory !== null) {
                const actorId = actorIdForMember(editing.member.id);
                const originalSet = new Set(originalDepartmentIds);
                const selectedSet = new Set(selectedDepartmentIds);
                for (const department of directory.departments) {
                    if (originalSet.has(department.id) === selectedSet.has(department.id)) {
                        continue;
                    }
                    const current =
                        directory.memberships.find(
                            (group) => group.department_id === department.id,
                        )?.actor_ids ?? [];
                    const next = selectedSet.has(department.id)
                        ? current.includes(actorId)
                            ? [...current]
                            : [...current, actorId]
                        : current.filter((candidate) => candidate !== actorId);
                    await replaceDepartmentMembers(orgId, department.id, next);
                }
            }
            const savedName = editing.member.name;
            setEditing(null);
            setEditorBaseline(null);
            setNotice(t("editorSaved", { name: savedName }));
            await load(true);
        } catch (failure) {
            const code = errorCode(failure);
            if (!rolesSaved && code === "stale_version") {
                setRolesStale(true);
                try {
                    const fresh = await getDirectory();
                    setSnapshot(fresh);
                    const member = fresh.members.find(
                        (candidate) => candidate.id === editing.member.id,
                    );
                    if (member === undefined) {
                        setEditing(null);
                        setRolesError(null);
                    } else {
                        setEditing({ member, departments: editing.departments });
                        setSelectedRoles(member.roles.filter(isDirectoryRole));
                        setSelectedDepartmentIds(
                            editing.departments.map((department) => department.id),
                        );
                        setRolesError(t("editorStale"));
                    }
                } catch {
                    setRolesError(t("editorFailed"));
                }
            } else if (!rolesSaved && code === "last_owner") {
                setRolesError(t("editorLastOwner"));
            } else if (!rolesSaved && code === "self_change") {
                setRolesError(t("editorSelf"));
            } else if (!rolesSaved && code === "role_not_grantable") {
                const target = highestDirectoryRole(editing.member.roles);
                setRolesError(
                    t("editorAuthority", {
                        role: roleLabel(target ?? selectedRoles[0] ?? "admin"),
                    }),
                );
            } else if (rolesSaved || departmentsChanged) {
                await resyncEditor(editing.member.id).catch(() => undefined);
                const detail = errorText(failure, "");
                setRolesError(
                    rolesSaved
                        ? detail === ""
                            ? t("editorRolesSavedDepartmentsFailed")
                            : `${t("editorRolesSavedDepartmentsFailed")} ${detail}`
                        : detail === ""
                          ? t("editorDepartmentsFailed")
                          : detail,
                );
            } else {
                setRolesError(errorText(failure, t("editorFailed")));
            }
        } finally {
            setSavingRoles(false);
        }
    }

    async function confirmRemoval() {
        if (removal === null || removing) return;
        if (removeName.trim() !== removal.member.name.trim()) return;
        setRemoving(true);
        setRemoveError(null);
        try {
            const result = await removeDirectoryMember(removal.member.id);
            const name = removal.member.name;
            setSnapshot((current) =>
                current === null
                    ? current
                    : {
                          ...current,
                          members: current.members.filter(
                              (member) => member.id !== removal.member.id,
                          ),
                      },
            );
            setCleanups((current) => [
                ...current,
                {
                    cleanupId: result.cleanup_id,
                    name,
                    status: result.status === "complete" ? "complete" : "pending",
                    checking: false,
                    error: false,
                },
            ]);
            setRemoval(null);
            setRemoveName("");
            setNotice(t("removedNotice", { name }));
        } catch (failure) {
            setRemoveError(errorText(failure, t("removeFailed")));
        } finally {
            setRemoving(false);
        }
    }

    const checkCleanup = useCallback(async (cleanupId: string) => {
        setCleanups((current) =>
            current.map((entry) =>
                entry.cleanupId === cleanupId
                    ? { ...entry, checking: true }
                    : entry,
            ),
        );
        try {
            const cleanup = await getDirectoryCleanup(cleanupId);
            setCleanups((current) =>
                current.map((entry) =>
                    entry.cleanupId === cleanupId
                        ? {
                              ...entry,
                              status:
                                  cleanup.status === "complete"
                                      ? "complete"
                                      : "pending",
                              checking: false,
                              error: false,
                          }
                        : entry,
                ),
            );
        } catch {
            setCleanups((current) =>
                current.map((entry) =>
                    entry.cleanupId === cleanupId
                        ? { ...entry, checking: false, error: true }
                        : entry,
                ),
            );
        }
    }, []);

    useEffect(() => {
        const pending = cleanups.filter(
            (entry) => entry.status === "pending" && !entry.error,
        );
        if (pending.length === 0) return;
        const timer = window.setTimeout(() => {
            for (const entry of pending) {
                void checkCleanup(entry.cleanupId);
            }
        }, CLEANUP_POLL_MS);
        return () => window.clearTimeout(timer);
    }, [checkCleanup, cleanups]);

    if (!allowed) {
        return (
            <div className="poph-co-stack">
                <SofaPermissionDenied
                    title={t("deniedTitle")}
                    description={t("deniedBody")}
                />
            </div>
        );
    }

    if (snapshot === null && loading) {
        return (
            <div className="poph-co-stack">
                <section className="poph-co-panel" aria-busy="true" aria-label={t("loading")}>
                    <SofaSkeleton lines={6} />
                </section>
            </div>
        );
    }

    if (snapshot === null) {
        return (
            <div className="poph-co-stack">
                <SofaErrorState
                    title={t("loadErrorTitle")}
                    description={error ?? t("loadErrorBody")}
                    retry={{ label: t("retry"), onClick: () => void load() }}
                />
            </div>
        );
    }

    const editorTarget = editing?.member ?? null;
    const editorSelf = editorTarget !== null && editorTarget.id === viewerId;
    const editorCanManage =
        editorTarget !== null && canManage(editorTarget);
    const editorRolesChanged =
        editorTarget !== null &&
        !sameSelection(
            selectedRoles,
            editorBaseline?.roles ??
                editorTarget.roles.filter(isDirectoryRole),
        );
    const editorDepartmentsChanged =
        editing !== null &&
        !sameSelection(
            selectedDepartmentIds,
            editorBaseline?.departmentIds ??
                editing.departments.map((department) => department.id),
        );
    const editorCanSave =
        editorTarget !== null &&
        !savingRoles &&
        (editorRolesChanged || editorDepartmentsChanged) &&
        (!editorRolesChanged ||
            (!editorSelf && editorCanManage && selectedRoles.length > 0));
    const canEditDepartments =
        actorHighest === "owner" ||
        actorHighest === "admin" ||
        actorHighest === "manager";
    const editorRemovalReason =
        editing === null ? null : removalReason(editing);
    const typedRemoval =
        removal !== null &&
        removeName.trim() === removal.member.name.trim();

    const personActions = (person: DirectoryPerson) => {
        const reason = removalReason(person);
        const actionsLabel = t("personActions", { name: person.member.name });
        return (
            <div
                className="poph-co-dir-actions"
                onClick={(event) => event.stopPropagation()}
            >
                <SofaButton
                    variant="secondary"
                    size="sm"
                    onClick={() => openEditor(person)}
                >
                    {t("editRoles")}
                </SofaButton>
                <SofaMenu
                    className="poph-co-dir-menu"
                    align="end"
                    label={actionsLabel}
                    items={[
                        {
                            id: "edit",
                            label: t("editRolesDepartments"),
                            icon: <IconPencil size={15} aria-hidden="true" />,
                            onSelect: () => openEditor(person),
                        },
                        {
                            id: "channels",
                            label: t("channelsAction"),
                            icon: <IconGlobe size={15} aria-hidden="true" />,
                            onSelect: () => setChannelsTarget(person),
                        },
                        {
                            id: "connect-whatsapp",
                            label: t("connectWhatsappAction"),
                            icon: <IconPhone size={15} aria-hidden="true" />,
                            onSelect: () =>
                                navigate(
                                    teamConnectPath(orgId, actorIdForMember(person.member.id)),
                                ),
                        },
                        {
                            id: "remove",
                            label:
                                reason === null
                                    ? t("remove")
                                    : `${t("remove")} · ${reason}`,
                            icon: <IconTrash size={15} aria-hidden="true" />,
                            danger: true,
                            disabled: reason !== null,
                            onSelect: () => openRemoval(person),
                        },
                    ]}
                    trigger={
                        <SofaIconButton label={actionsLabel} size={32}>
                            <IconMoreHorizontal size={16} aria-hidden="true" />
                        </SofaIconButton>
                    }
                />
            </div>
        );
    };

    const personCell = (person: DirectoryPerson) => {
        const channelCount = ownedCounts[actorIdForMember(person.member.id)] ?? 0;
        const channelLabel =
            channelCount === 1
                ? tr("channels.countOne")
                : tr("channels.countMany", { count: channelCount });
        return (
            <div className="poph-co-dir-person">
                <SofaAvatar
                    name={person.member.name || person.member.email}
                    size={34}
                    identity="members"
                />
                <span className="poph-co-dir-person__text">
                    <span className="poph-co-dir-person__name-row">
                        <span className="poph-co-table__label">
                            {person.member.name}
                        </span>
                        {channelCount > 0 && (
                            <span
                                className="poph-co-dir-person__channels"
                                title={channelLabel}
                            >
                                <SofaCountChip>
                                    <span aria-hidden="true">{channelCount}</span>
                                    <span className="sofa-visually-hidden">
                                        {channelLabel}
                                    </span>
                                </SofaCountChip>
                            </span>
                        )}
                    </span>
                    <span className="poph-co-dir-person__email">
                        {person.member.email}
                    </span>
                </span>
            </div>
        );
    };

    const roleTags = (roles: readonly string[]) => (
        <span className="poph-co-dir-roles">
            {roles.map((role) => (
                <SofaTag key={role} tier={roleTier(role)}>
                    {roleLabel(role)}
                </SofaTag>
            ))}
        </span>
    );

    const departmentTags = (person: DirectoryPerson) =>
        person.departments.length === 0 ? (
            <span className="poph-co-muted">
                {partialFailure
                    ? t("departmentsUnavailable")
                    : t("noDepartment")}
            </span>
        ) : (
            <span className="poph-co-dir-departments">
                {person.departments.map((department) => (
                    <span
                        key={department.id}
                        className="poph-co-dir-department"
                        title={department.name}
                    >
                        <DepartmentAvatar
                            id={department.id}
                            name={department.name}
                            size={14}
                        />
                        {department.name}
                    </span>
                ))}
            </span>
        );

    const inviteActions = (row: InviteRow) => (
        <div className="poph-co-dir-actions">
            {row.expired ? (
                <SofaButton
                    variant="secondary"
                    size="sm"
                    onClick={() =>
                        openInvite({
                            email: row.invitation.email,
                            role: isDirectoryRole(row.invitation.role)
                                ? row.invitation.role
                                : undefined,
                        })
                    }
                >
                    {t("sendNewInvitation")}
                </SofaButton>
            ) : (
                <SofaButton
                    variant="secondary"
                    size="sm"
                    loading={resending === row.invitation.id}
                    disabled={resending !== null}
                    onClick={() => void resend(row.invitation)}
                >
                    {t("resend")}
                </SofaButton>
            )}
        </div>
    );

    const inviteDelivery = (row: InviteRow) => {
        const state = deliveryState(row.invitation, row.expired, t);
        return (
            <SofaStatusIndicator tone={state.tone}>
                {state.label}
            </SofaStatusIndicator>
        );
    };

    return (
        <div className="poph-co-stack">
            {notice !== null && (
                <SofaBanner
                    tone="success"
                    className="poph-co-notice"
                    title={notice}
                    dismissLabel={t("dismiss")}
                    onDismiss={() => setNotice(null)}
                />
            )}
            {failureNotice !== null && (
                <SofaBanner
                    tone="danger"
                    className="poph-co-notice"
                    title={failureNotice}
                    dismissLabel={t("dismiss")}
                    onDismiss={() => setFailureNotice(null)}
                />
            )}
            {partialFailure && (
                <SofaBanner
                    tone="warn"
                    className="poph-co-notice"
                    title={t("departmentsErrorTitle")}
                >
                    {t("departmentsErrorBody")}
                </SofaBanner>
            )}
            {error !== null && (
                <SofaBanner
                    tone="danger"
                    className="poph-co-notice"
                    title={t("loadErrorTitle")}
                    action={
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            onClick={() => void load()}
                        >
                            {t("retry")}
                        </SofaButton>
                    }
                    dismissLabel={t("dismiss")}
                    onDismiss={() => setError(null)}
                >
                    {error}
                </SofaBanner>
            )}

            <section className="poph-co-panel" aria-labelledby="poph-co-users">
                <div className="poph-co-panel__head">
                    <div>
                        <h2 id="poph-co-users" className="poph-co-panel__title">
                            {t("title")} <SofaCountChip>{people.length}</SofaCountChip>
                        </h2>
                        <p className="poph-co-muted poph-co-panel__subtitle">
                            {people.length === 1
                                ? t("countOne", { count: people.length })
                                : t("countMany", { count: people.length })}
                        </p>
                    </div>
                    <div className="poph-co-panel__actions">
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            icon={<IconRefresh size={14} aria-hidden="true" />}
                            loading={loading}
                            onClick={() => void load()}
                        >
                            {t("refresh")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            size="sm"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                            onClick={() => openInvite()}
                        >
                            {t("invite")}
                        </SofaButton>
                    </div>
                </div>

                {mobile ? (
                    people.length === 0 ? (
                        <SofaEmptyState
                            icon={<IconUsers size={22} aria-hidden="true" />}
                            title={t("emptyTitle")}
                            description={t("emptyBody")}
                            action={
                                <SofaButton
                                    variant="primary"
                                    onClick={() => openInvite()}
                                >
                                    {t("invite")}
                                </SofaButton>
                            }
                        />
                    ) : (
                        <div className="poph-co-access-cards">
                            {people.map((person) => (
                                <article
                                    key={person.member.id}
                                    className="poph-co-access-card poph-co-access-card--clickable"
                                    tabIndex={0}
                                    onClick={() => openEditor(person)}
                                    onKeyDown={(event) => {
                                        if (event.target !== event.currentTarget) return;
                                        if (event.key === "Enter" || event.key === " ") {
                                            event.preventDefault();
                                            openEditor(person);
                                        }
                                    }}
                                >
                                    <div className="poph-co-access-card__top">
                                        {personCell(person)}
                                    </div>
                                    <div className="poph-co-dir-roles">
                                        {roleTags(person.member.roles)}
                                    </div>
                                    <div>{departmentTags(person)}</div>
                                    {personActions(person)}
                                </article>
                            ))}
                        </div>
                    )
                ) : (
                    <SofaTable
                        className="poph-co-dir-table"
                        label={t("title")}
                        columns={[
                            personColumn.accessor(
                                (person) => person.member.name,
                                {
                                    id: "person",
                                    header: t("columnPerson"),
                                    size: 320,
                                    cell: (info) => personCell(info.row.original),
                                },
                            ),
                            personColumn.accessor(
                                (person) => person.member.roles.join(" "),
                                {
                                    id: "roles",
                                    header: t("columnRoles"),
                                    size: 220,
                                    cell: (info) =>
                                        roleTags(info.row.original.member.roles),
                                },
                            ),
                            personColumn.accessor(
                                (person) =>
                                    person.departments
                                        .map((department) => department.name)
                                        .join(" "),
                                {
                                    id: "departments",
                                    header: t("columnDepartments"),
                                    size: 300,
                                    cell: (info) =>
                                        departmentTags(info.row.original),
                                },
                            ),
                            personColumn.display({
                                id: "actions",
                                header: t("columnActions"),
                                size: 220,
                                cell: (info) => personActions(info.row.original),
                            }),
                        ]}
                        data={people}
                        getRowId={(person) => person.member.id}
                        onRowClick={(person) => openEditor(person)}
                        empty={
                            <SofaEmptyState
                                icon={<IconUsers size={22} aria-hidden="true" />}
                                title={t("emptyTitle")}
                                description={t("emptyBody")}
                                action={
                                    <SofaButton
                                        variant="primary"
                                        onClick={() => openInvite()}
                                    >
                                        {t("invite")}
                                    </SofaButton>
                                }
                            />
                        }
                    />
                )}
            </section>

            <section
                className="poph-co-panel"
                aria-labelledby="poph-co-invitations"
            >
                <div className="poph-co-panel__head">
                    <div>
                        <h2
                            id="poph-co-invitations"
                            className="poph-co-panel__title"
                        >
                            {t("invitesTitle")}{" "}
                            <SofaCountChip>{pendingInvites}</SofaCountChip>
                        </h2>
                        <p className="poph-co-muted poph-co-panel__subtitle">
                            {pendingInvites === 1
                                ? t("invitesCountOne", {
                                      count: pendingInvites,
                                  })
                                : t("invitesCountMany", {
                                      count: pendingInvites,
                                  })}
                        </p>
                    </div>
                </div>

                {inviteRows.length === 0 ? (
                    <p className="poph-co-empty">{t("invitesEmpty")}</p>
                ) : mobile ? (
                    <div className="poph-co-access-cards">
                        {inviteRows.map((row) => (
                            <article
                                key={row.invitation.id}
                                className="poph-co-access-card"
                            >
                                <div className="poph-co-access-card__top">
                                    <span className="poph-co-table__label">
                                        {row.invitation.email}
                                    </span>
                                    {inviteDelivery(row)}
                                </div>
                                <div className="poph-co-access-card__meta">
                                    <SofaTag
                                        tier={roleTier(row.invitation.role)}
                                    >
                                        {roleLabel(row.invitation.role)}
                                    </SofaTag>
                                    <span>
                                        {relativeExpiry(row.invitation.expires_at, t)}
                                    </span>
                                </div>
                                {inviteActions(row)}
                            </article>
                        ))}
                    </div>
                ) : (
                    <SofaTable
                        className="poph-co-dir-table"
                        label={t("invitesTitle")}
                        columns={[
                            inviteColumn.accessor(
                                (row) => row.invitation.email,
                                {
                                    id: "email",
                                    header: t("columnInviteEmail"),
                                    size: 280,
                                    cell: (info) => (
                                        <span className="poph-co-table__label">
                                            {info.getValue()}
                                        </span>
                                    ),
                                },
                            ),
                            inviteColumn.accessor(
                                (row) => row.invitation.role,
                                {
                                    id: "role",
                                    header: t("columnInviteRole"),
                                    size: 140,
                                    cell: (info) => (
                                        <SofaTag
                                            tier={roleTier(info.getValue())}
                                        >
                                            {roleLabel(info.getValue())}
                                        </SofaTag>
                                    ),
                                },
                            ),
                            inviteColumn.accessor(
                                (row) =>
                                    deliveryState(
                                        row.invitation,
                                        row.expired,
                                        t,
                                    ).label,
                                {
                                    id: "delivery",
                                    header: t("columnDelivery"),
                                    size: 170,
                                    cell: (info) =>
                                        inviteDelivery(info.row.original),
                                },
                            ),
                            inviteColumn.accessor(
                                (row) =>
                                    relativeExpiry(
                                        row.invitation.expires_at,
                                        t,
                                    ),
                                {
                                    id: "expires",
                                    header: t("columnExpires"),
                                    size: 180,
                                    cell: (info) => (
                                        <span className="poph-co-muted">
                                            {info.getValue()}
                                        </span>
                                    ),
                                },
                            ),
                            inviteColumn.display({
                                id: "actions",
                                header: t("columnInviteActions"),
                                size: 180,
                                cell: (info) =>
                                    inviteActions(info.row.original),
                            }),
                        ]}
                        data={inviteRows}
                        getRowId={(row) => row.invitation.id}
                    />
                )}
            </section>

            {cleanups.length > 0 && (
                <section
                    className="poph-co-panel"
                    aria-labelledby="poph-co-cleanups"
                >
                    <div className="poph-co-panel__head">
                        <div>
                            <h2
                                id="poph-co-cleanups"
                                className="poph-co-panel__title"
                            >
                                {t("cleanupTitle")}{" "}
                                <SofaCountChip>{cleanups.length}</SofaCountChip>
                            </h2>
                            <p className="poph-co-muted poph-co-panel__subtitle">
                                {t("cleanupBody")}
                            </p>
                        </div>
                    </div>
                    <div className="poph-co-access-cards">
                        {cleanups.map((entry) => (
                            <article
                                key={entry.cleanupId}
                                className="poph-co-access-card"
                            >
                                <div className="poph-co-access-card__top">
                                    <span className="poph-co-table__label">
                                        {entry.name}
                                    </span>
                                    <SofaStatusIndicator
                                        tone={
                                            entry.status === "complete"
                                                ? "success"
                                                : "attention"
                                        }
                                    >
                                        {entry.status === "complete"
                                            ? t("cleanupComplete")
                                            : t("cleanupPending")}
                                    </SofaStatusIndicator>
                                </div>
                                {entry.error && (
                                    <span className="poph-co-muted">
                                        {t("cleanupFailed")}
                                    </span>
                                )}
                                <div className="poph-co-access-card__actions">
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        loading={entry.checking}
                                        disabled={
                                            entry.status === "complete" ||
                                            entry.checking
                                        }
                                        onClick={() =>
                                            void checkCleanup(entry.cleanupId)
                                        }
                                    >
                                        {entry.checking
                                            ? t("cleanupChecking")
                                            : t("cleanupRefresh")}
                                    </SofaButton>
                                </div>
                            </article>
                        ))}
                    </div>
                </section>
            )}

            <SofaModal
                open={inviteOpen}
                onOpenChange={(open) => {
                    if (!open) closeInvite();
                }}
                title={t("inviteTitle")}
                description={t("inviteDescription")}
                closeLabel={t("close")}
                size="sm"
                footer={
                    <>
                        <SofaButton
                            variant="secondary"
                            disabled={inviting}
                            onClick={closeInvite}
                        >
                            {t("cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            loading={inviting}
                            onClick={() => void submitInvite()}
                        >
                            {t("inviteSubmit")}
                        </SofaButton>
                    </>
                }
            >
                <div className="poph-co-form">
                    {inviteError !== null && (
                        <SofaBanner tone="danger">{inviteError}</SofaBanner>
                    )}
                    <SofaField
                        label={t("inviteEmailLabel")}
                        error={inviteEmailError}
                        required
                    >
                        {(control) => (
                            <SofaInput
                                {...controlProps(control)}
                                type="email"
                                autoComplete="off"
                                autoFocus
                                value={inviteEmail}
                                onChange={(event) =>
                                    setInviteEmail(event.target.value)
                                }
                            />
                        )}
                    </SofaField>
                    <SofaField label={t("inviteRoleLabel")}>
                        {(control) => (
                            <SofaSelect
                                {...controlProps(control)}
                                value={inviteRole}
                                onChange={(event) =>
                                    setInviteRole(
                                        event.target.value as DirectoryRole,
                                    )
                                }
                            >
                                {grantable.map((role) => (
                                    <option key={role} value={role}>
                                        {roleLabel(role)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                </div>
            </SofaModal>

            <SofaModal
                open={editing !== null}
                onOpenChange={(open) => {
                    if (!open) closeEditor();
                }}
                title={t("editorTitle")}
                description={
                    editorTarget === null
                        ? undefined
                        : t("editorDescription", {
                              name: editorTarget.name,
                              email: editorTarget.email,
                          })
                }
                closeLabel={t("close")}
                size="lg"
                footer={
                    <div className="poph-co-dir-footer">
                        <div>
                            {editorRemovalReason !== null && (
                                <p className="poph-co-muted">
                                    {editorRemovalReason}
                                </p>
                            )}
                        </div>
                        <div className="poph-co-panel__actions">
                            <SofaButton
                                variant="danger"
                                icon={<IconTrash size={14} aria-hidden="true" />}
                                disabled={
                                    editorRemovalReason !== null ||
                                    savingRoles ||
                                    editing === null
                                }
                                title={editorRemovalReason ?? undefined}
                                onClick={() => {
                                    if (editing === null) return;
                                    const person =
                                        people.find(
                                            (candidate) =>
                                                candidate.member.id ===
                                                editing.member.id,
                                        ) ?? editing;
                                    setEditing(null);
                                    openRemoval(person);
                                }}
                            >
                                {t("remove")}
                            </SofaButton>
                            <SofaButton
                                variant="secondary"
                                disabled={savingRoles}
                                onClick={closeEditor}
                            >
                                {t("cancel")}
                            </SofaButton>
                            <SofaButton
                                variant="primary"
                                loading={savingRoles}
                                disabled={!editorCanSave}
                                onClick={() => void saveEditor()}
                            >
                                {t("editorSave")}
                            </SofaButton>
                        </div>
                    </div>
                }
            >
                <div className="poph-co-form">
                    {rolesError !== null && (
                        <SofaBanner tone={rolesStale ? "warn" : "danger"}>
                            {rolesError}
                        </SofaBanner>
                    )}
                    {editorTarget !== null && (
                        <>
                            <section
                                className="poph-co-dir-section"
                                aria-label={t("editorIdentity")}
                            >
                                <h3 className="poph-co-dir-section__title">
                                    {t("editorIdentity")}
                                </h3>
                                <dl className="poph-co-dir-impact">
                                    <div>
                                        <dt>{t("identityName")}</dt>
                                        <dd>{editorTarget.name}</dd>
                                    </div>
                                    <div>
                                        <dt>{t("inviteEmailLabel")}</dt>
                                        <dd>{editorTarget.email}</dd>
                                    </div>
                                    <div>
                                        <dt>{t("identityStatus")}</dt>
                                        <dd>{editorTarget.status}</dd>
                                    </div>
                                </dl>
                                <p className="poph-co-muted">
                                    {t("identityManagedNote")}
                                </p>
                            </section>
                            <section
                                className="poph-co-dir-section"
                                aria-label={t("columnRoles")}
                            >
                                <h3 className="poph-co-dir-section__title">
                                    {t("columnRoles")}
                                </h3>
                                {DIRECTORY_ROLES.map((role) => (
                                    <SofaCheckbox
                                        key={role}
                                        label={roleLabel(role)}
                                        description={editRoleReason(role)}
                                        checked={selectedRoles.includes(role)}
                                        disabled={editRoleReason(role) !== undefined}
                                        onChange={(event) =>
                                            toggleRole(role, event.target.checked)
                                        }
                                    />
                                ))}
                            </section>
                            <section
                                className="poph-co-dir-section"
                                aria-label={t("columnDepartments")}
                            >
                                <h3 className="poph-co-dir-section__title">
                                    {t("columnDepartments")}
                                </h3>
                                {directory === null ? (
                                    <p className="poph-co-muted">
                                        {t("departmentsUnavailable")}
                                    </p>
                                ) : (
                                    directory.departments.map((department) => (
                                        <SofaCheckbox
                                            key={department.id}
                                            label={department.name}
                                            checked={selectedDepartmentIds.includes(
                                                department.id,
                                            )}
                                            disabled={
                                                !canEditDepartments || savingRoles
                                            }
                                            onChange={(event) =>
                                                toggleDepartment(
                                                    department.id,
                                                    event.target.checked,
                                                )
                                            }
                                        />
                                    ))
                                )}
                            </section>
                        </>
                    )}
                </div>
            </SofaModal>

            <SofaModal
                open={removal !== null}
                onOpenChange={(open) => {
                    if (!open) closeRemoval();
                }}
                title={
                    removal === null
                        ? t("remove")
                        : t("removeTitle", { name: removal.member.name })
                }
                description={
                    removal === null
                        ? undefined
                        : t("removeDescription", {
                              name: removal.member.name,
                          })
                }
                closeLabel={t("close")}
                size="sm"
                footer={
                    <>
                        <SofaButton
                            variant="secondary"
                            disabled={removing}
                            onClick={closeRemoval}
                        >
                            {t("cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="danger"
                            loading={removing}
                            disabled={!typedRemoval || removing}
                            onClick={() => void confirmRemoval()}
                        >
                            {t("removeConfirm")}
                        </SofaButton>
                    </>
                }
            >
                {removal !== null && (
                    <div className="poph-co-form">
                        {removeError !== null && (
                            <SofaBanner
                                tone="danger"
                                title={t("removeFailed")}
                            >
                                {removeError}
                            </SofaBanner>
                        )}
                        <dl className="poph-co-dir-impact">
                            <div>
                                <dt>{t("removeImpactRoles")}</dt>
                                <dd>{roleTags(removal.member.roles)}</dd>
                            </div>
                            <div>
                                <dt>{t("removeImpactDepartments")}</dt>
                                <dd>{departmentTags(removal)}</dd>
                            </div>
                        </dl>
                        <p className="poph-co-muted">
                            {t("removeImpactAccess")}
                        </p>
                        <SofaField
                            label={t("removeTypeLabel", {
                                name: removal.member.name,
                            })}
                            error={
                                removeName.trim() !== "" && !typedRemoval
                                    ? t("removeTypeMismatch")
                                    : undefined
                            }
                        >
                            {(control) => (
                                <SofaInput
                                    {...controlProps(control)}
                                    autoComplete="off"
                                    autoFocus
                                    value={removeName}
                                    onChange={(event) =>
                                        setRemoveName(event.target.value)
                                    }
                                />
                            )}
                        </SofaField>
                    </div>
                )}
            </SofaModal>

            <MemberChannelsDialog
                open={channelsTarget !== null}
                orgId={orgId}
                actorId={
                    channelsTarget === null
                        ? ""
                        : actorIdForMember(channelsTarget.member.id)
                }
                name={channelsTarget?.member.name ?? ""}
                onOpenChange={(open) => {
                    if (!open) {
                        setChannelsTarget(null);
                        refreshOwnedCounts();
                    }
                }}
                onChanged={refreshOwnedCounts}
            />
        </div>
    );
}
