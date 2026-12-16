import { ApiError, request } from "../../api/client";
import { ModuleError } from "./contract";

export type CaseLoader = (orgId: string, caseId: string) => Promise<unknown>;

export type CaseNavigator = (to: string) => void;

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function caseConversationId(value: unknown): string | null {
    if (!isRecord(value)) return null;
    const conversationId = value["conversation_id"];
    if (typeof conversationId !== "string") return null;
    const trimmed = conversationId.trim();
    return trimmed === "" ? null : trimmed;
}

export async function loadCaseDetail(orgId: string, caseId: string): Promise<unknown> {
    return request<unknown>(
        `/admin/v1/orgs/${encodeURIComponent(orgId)}/cases/${encodeURIComponent(caseId)}`,
    );
}

export function createOpenCase(
    orgId: string,
    navigate: CaseNavigator,
    loadCase: CaseLoader = loadCaseDetail,
): (caseId: string) => Promise<void> {
    return async (caseId: string): Promise<void> => {
        if (typeof caseId !== "string" || caseId.trim() === "" || orgId.trim() === "") {
            throw new ModuleError("invalid_case_id");
        }
        let detail: unknown;
        try {
            detail = await loadCase(orgId, caseId.trim());
        } catch (error) {
            if (error instanceof ModuleError) throw error;
            if (error instanceof ApiError) {
                if (error.status === 404) {
                    throw new ModuleError("case_not_found", 404);
                }
                throw error.status > 0
                    ? new ModuleError("case_unavailable", error.status)
                    : new ModuleError("case_unavailable");
            }
            throw new ModuleError("case_unavailable");
        }
        const conversationId = caseConversationId(detail);
        if (conversationId === null) {
            throw new ModuleError("case_without_conversation");
        }
        navigate(
            `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
        );
    };
}
