import { useEffect, useRef } from "react";
import { Slot, useLocalSearchParams, useRouter } from "expo-router";
import type { Org } from "@console/api/client";
import { findOrgByTenant, useSession } from "../../../src/session";
import { OrgEventsProvider, OrgShell } from "../../../src/shell";

export default function OrgLayout() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    const orgId = raw ?? "";
    const router = useRouter();
    const { session } = useSession();
    const knownOrgs = useRef(new Map<string, Org>());
    const resolved =
        session === null || orgId === "" ? undefined : findOrgByTenant(session.orgs, orgId);
    if (resolved !== undefined) {
        knownOrgs.current.set(orgId, resolved);
        knownOrgs.current.set(resolved.id, resolved);
    }
    const org =
        session === null || orgId === "" ? undefined : (resolved ?? knownOrgs.current.get(orgId));

    useEffect(() => {
        if (session !== null && org === undefined) router.replace("/orgs");
    }, [session, org, router]);

    if (org === undefined) return null;

    return (
        <OrgEventsProvider orgId={org.id}>
            <OrgShell orgId={org.id}>
                <Slot />
            </OrgShell>
        </OrgEventsProvider>
    );
}
