import type { BrowserContext } from "@playwright/test";

export interface DirectoryMemberSeed {
    id: string;
    name: string;
    email: string;
    roles: string[];
    status?: string;
    version?: string;
}

export interface DirectoryInvitationSeed {
    id: string;
    email: string;
    role: string;
    status?: string;
    delivery?: string;
    expires_at?: string;
    created_at?: string;
}

export interface DirectoryRoutesOptions {
    organizationId: string;
    signedIn: {
        sub: string;
        name: string;
        email: string;
        roles: string[];
    };
    members?: DirectoryMemberSeed[];
    invitations?: DirectoryInvitationSeed[];
}

export const SEEDED_MEMBER_ID = "usr_e2e_member";
export const SEEDED_OWNER_ID = "usr_e2e_owner";

export const SEEDED_MEMBER: DirectoryMemberSeed = {
    id: SEEDED_MEMBER_ID,
    name: "E2E Member",
    email: "member@e2e.invalid",
    roles: ["operator"],
    status: "active",
    version: "1",
};

export const SEEDED_OWNER: DirectoryMemberSeed = {
    id: SEEDED_OWNER_ID,
    name: "E2E Owner",
    email: "owner@e2e.invalid",
    roles: ["owner"],
    status: "active",
    version: "1",
};

function normalizeMember(member: DirectoryMemberSeed): DirectoryMemberSeed {
    return {
        id: member.id,
        name: member.name,
        email: member.email,
        roles: [...member.roles],
        status: member.status ?? "active",
        version: member.version ?? "1",
    };
}

function normalizeInvitation(invitation: DirectoryInvitationSeed): DirectoryInvitationSeed {
    const now = new Date().toISOString();
    const expiry = new Date(Date.now() + 72 * 60 * 60 * 1000).toISOString();
    return {
        id: invitation.id,
        email: invitation.email,
        role: invitation.role,
        status: invitation.status ?? "pending",
        delivery: invitation.delivery ?? "delivered",
        created_at: invitation.created_at ?? now,
        expires_at: invitation.expires_at ?? expiry,
    };
}

export function directoryMembersFor(
    signedIn: DirectoryRoutesOptions["signedIn"],
    extra?: DirectoryMemberSeed[],
): DirectoryMemberSeed[] {
    if (extra !== undefined) {
        return extra.map(normalizeMember);
    }
    const self: DirectoryMemberSeed = normalizeMember({
        id: signedIn.sub,
        name: signedIn.name,
        email: signedIn.email,
        roles: [...signedIn.roles],
    });
    const other = self.id === SEEDED_MEMBER_ID ? SEEDED_OWNER : SEEDED_MEMBER;
    if (self.id === other.id) {
        return [self];
    }
    return [self, normalizeMember(other)];
}

export async function installDirectoryRoutes(
    context: BrowserContext,
    options: DirectoryRoutesOptions,
): Promise<void> {
    const members = directoryMembersFor(options.signedIn, options.members);
    const invitations = (options.invitations ?? []).map(normalizeInvitation);
    let sequence = 0;

    const nextId = (prefix: string): string => {
        sequence += 1;
        return `${prefix}_${sequence}_${Date.now().toString(36)}`;
    };

    await context.route(/\/v1\/directory\//, async (route) => {
        const request = route.request();
        const method = request.method().toUpperCase();
        const parsed = new URL(request.url());
        const segments = parsed.pathname
            .split("/")
            .filter((segment) => segment !== "")
            .map((segment) => decodeURIComponent(segment));
        if (segments[0] !== "v1" || segments[1] !== "directory") {
            await route.continue();
            return;
        }
        const respond = async (status: number, body: unknown): Promise<void> => {
            await route.fulfill({
                status,
                contentType: "application/json",
                body: JSON.stringify(body ?? {}),
            });
        };
        const readJson = (): Record<string, unknown> => {
            try {
                const parsedBody = request.postDataJSON() as unknown;
                return parsedBody !== null && typeof parsedBody === "object" && !Array.isArray(parsedBody)
                    ? (parsedBody as Record<string, unknown>)
                    : {};
            } catch {
                return {};
            }
        };
        const area = segments[2] ?? "";
        if (area === "members" && segments.length === 3 && method === "GET") {
            await respond(200, {
                organization_id: options.organizationId,
                members,
                invitations,
            });
            return;
        }
        if (area === "team" && segments.length === 3 && method === "GET") {
            await respond(200, {
                people: members.map((member) => ({
                    id: member.id,
                    name: member.name,
                    email: member.email,
                })),
            });
            return;
        }
        if (area === "invitations" && segments.length === 3) {
            if (method === "GET") {
                await respond(200, { items: invitations, invitations });
                return;
            }
            if (method === "POST") {
                const payload = readJson();
                const email = typeof payload.email === "string" ? payload.email : "";
                const role = typeof payload.role === "string" ? payload.role : "viewer";
                if (email.trim() === "") {
                    await respond(422, {
                        code: "validation_error",
                        message: "email is required",
                        details: { field: "email" },
                    });
                    return;
                }
                const created = normalizeInvitation({
                    id: nextId("inv"),
                    email,
                    role,
                    status: "pending",
                    delivery: "delivered",
                });
                invitations.push(created);
                await respond(201, { invitation: created });
                return;
            }
        }
        if (area === "members" && segments.length === 5 && segments[4] === "roles" && method === "PUT") {
            const memberId = segments[3] ?? "";
            const member = members.find((entry) => entry.id === memberId);
            if (member === undefined) {
                await respond(404, { code: "not_found", message: "member not found" });
                return;
            }
            const payload = readJson();
            const roles = Array.isArray(payload.roles)
                ? payload.roles.filter((role): role is string => typeof role === "string")
                : member.roles;
            const expected = typeof payload.version === "string" ? payload.version : member.version ?? "1";
            if ((member.version ?? "1") !== expected) {
                await respond(409, {
                    code: "stale_version",
                    message: "the member changed since it was read",
                });
                return;
            }
            const nextVersion = String(Number.parseInt(member.version ?? "1", 10) + 1 || 2);
            const updated: DirectoryMemberSeed = {
                ...member,
                roles,
                version: nextVersion,
            };
            const index = members.findIndex((entry) => entry.id === memberId);
            members.splice(index, 1, updated);
            await respond(200, { member: updated });
            return;
        }
        if (area === "members" && segments.length === 4 && method === "DELETE") {
            const memberId = segments[3] ?? "";
            const index = members.findIndex((entry) => entry.id === memberId);
            if (index < 0) {
                await respond(404, { code: "not_found", message: "member not found" });
                return;
            }
            members.splice(index, 1);
            await respond(202, { cleanup_id: nextId("cl"), status: "pending" });
            return;
        }
        if (area === "cleanup" && segments.length === 4 && method === "GET") {
            await respond(200, { status: "complete" });
            return;
        }
        await route.continue();
    });
}
