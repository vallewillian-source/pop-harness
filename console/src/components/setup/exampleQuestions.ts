export type ExampleQuestions = {
    questions: string[];
    notice: string | null;
};

const STORAGE_PREFIX = "poph-console.example-questions";

function storageKey(orgId: string, agentId: string): string {
    return `${STORAGE_PREFIX}.${orgId}.${agentId}`;
}

export function parseExampleQuestions(value: unknown): ExampleQuestions | null {
    if (value === null || typeof value !== "object") return null;
    const record = value as { questions?: unknown; notice?: unknown };
    if (!Array.isArray(record.questions)) return null;
    const questions = record.questions
        .filter((item): item is string => typeof item === "string")
        .map((item) => item.trim())
        .filter((item) => item !== "");
    if (questions.length === 0) return null;
    const notice =
        typeof record.notice === "string" && record.notice.trim() !== ""
            ? record.notice.trim()
            : null;
    return { questions, notice };
}

export function saveExampleQuestions(
    orgId: string,
    agentId: string,
    value: ExampleQuestions,
): void {
    try {
        window.sessionStorage.setItem(storageKey(orgId, agentId), JSON.stringify(value));
    } catch {
        return;
    }
}

export function readExampleQuestions(orgId: string, agentId: string): ExampleQuestions | null {
    try {
        const raw = window.sessionStorage.getItem(storageKey(orgId, agentId));
        if (raw === null) return null;
        return parseExampleQuestions(JSON.parse(raw) as unknown);
    } catch {
        return null;
    }
}
