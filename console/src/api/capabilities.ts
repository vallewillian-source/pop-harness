import { useEffect, useState } from "react";
import type { components } from "./schema";
import { request as httpRequest } from "./client";

export type Capabilities = components["schemas"]["CapabilitiesJson"];
export type LlmCapability = components["schemas"]["LlmCapabilityJson"];

export async function getCapabilities(org: string): Promise<Capabilities> {
    return httpRequest<Capabilities>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/capabilities`,
    );
}

export type CapabilitiesState = {
    capabilities: Capabilities | null;
    loading: boolean;
};

export function useCapabilities(orgId: string | null | undefined): CapabilitiesState {
    const [capabilities, setCapabilities] = useState<Capabilities | null>(null);
    const [loading, setLoading] = useState<boolean>(orgId !== null && orgId !== undefined && orgId !== "");

    useEffect(() => {
        if (orgId === null || orgId === undefined || orgId === "") {
            setCapabilities(null);
            setLoading(false);
            return;
        }
        let alive = true;
        setLoading(true);
        getCapabilities(orgId).then(
            (data) => {
                if (alive) {
                    setCapabilities(data);
                    setLoading(false);
                }
            },
            () => {
                if (alive) {
                    setCapabilities(null);
                    setLoading(false);
                }
            },
        );
        return () => {
            alive = false;
        };
    }, [orgId]);

    return { capabilities, loading };
}
