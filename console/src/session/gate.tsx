import type { ReactNode } from "react";
import { Navigate, useParams } from "react-router-dom";
import { useSession } from "./Session";

export function AdminOnly({ children }: { children: ReactNode }) {
    const { session, booting, canAdmin } = useSession();
    if (booting && session === null) return null;
    if (!canAdmin) return <Navigate to="/" replace />;
    return <>{children}</>;
}

export function OrgAdminOnly({ children }: { children: ReactNode }) {
    const { orgId = "" } = useParams();
    const { session, booting, canAdmin } = useSession();
    if (booting && session === null) return null;
    if (!canAdmin) {
        return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/inicio`} replace />;
    }
    return <>{children}</>;
}

export function OrgWriteOnly({ children }: { children: ReactNode }) {
    const { orgId = "" } = useParams();
    const { session, booting, canWrite } = useSession();
    if (booting && session === null) return null;
    if (!canWrite) {
        return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/inicio`} replace />;
    }
    return <>{children}</>;
}
