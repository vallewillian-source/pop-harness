export const ENABLED_TOOLS = ["consultar_base", "buscar_produto", "enviar_arquivo", "transferir"];

export function enabledToolsBody(agentName: string): Record<string, unknown> {
    return {
        structured: {
            identity: { name: agentName, role: "", company: "", company_description: "" },
            principles: [],
            scope: { does: "", does_not: "", handoff: { department_id: "", reasons: [] } },
            flow_steps: [],
            tone: {
                language: "en",
                style: "professional",
                emoji_policy: "moderate",
                format: "simple_lists",
                extra_restrictions: "",
            },
            tools: ENABLED_TOOLS.map((name) => ({ name, enabled: true, when_to_use: "" })),
            extra_instructions: "",
        },
    };
}
