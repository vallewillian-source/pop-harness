
import { afterEach, describe, expect, it } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { I18nProvider, setLocale } from "../i18n";

afterEach(() => {
    setLocale("pt-BR");
});
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { AgentIntegrations } from "./AgentIntegrations";

const ORG = "org_1";
const AGENT = "ag_1";
const LIST = `/agents/${AGENT}/integrations`;

const AGENT_JSON = {
    id: AGENT,
    org_id: ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "",
    status: "active",
    default_department_id: "dep_1",
    human_handoff_enabled: false,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

type Integration = {
    id: string;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    has_secret: boolean;
    configuration?: Record<string, unknown> | null;
    secrets_filled?: string[] | null;
};

function integration(partial: Partial<Integration> & { id: string }): Integration {
    return {
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: false,
        configuration: null,
        secrets_filled: [],
        ...partial,
    };
}

const MANIFEST_ECHO = {
    name: "Eco (exemplo)",
    kind: "eco",
    version: "0.1.0",
    protocol: 1,
    configuration: {
        type: "object",
        properties: {
            mode: {
                type: "string",
                enum: ["inverter"],
                default: "inverter",
                description: "O eco só tem o modo que inverte o texto.",
            },
            sender: {
                type: "string",
                minLength: 1,
                title: "Nome do remetente",
                description: "Nome que o eco assina nas respostas.",
            },
        },
        required: ["sender"],
    },
    secrets: {
        type: "object",
        properties: {
            token: {
                type: "string",
                title: "Token do canal",
                description: "Credencial que o eco receberia do canal no handshake.",
            },
        },
        required: ["token"],
    },
};

const MANIFEST_SMS = {
    name: "SMS (exemplo)",
    kind: "sms",
    version: "1.0.0",
    protocol: 1,
    configuration: {
        type: "object",
        properties: {
            sender: { type: "string", title: "Remetente" },
            attempts: { type: "integer", minimum: 1, maximum: 5, default: 3 },
        },
        required: ["sender"],
    },
    secrets: {
        type: "object",
        properties: { key: { type: "string", title: "Chave" } },
    },
};

const MANIFESTS: Record<string, unknown> = { eco: MANIFEST_ECHO, sms: MANIFEST_SMS };

function build() {
    return render(
        <I18nProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/integrations`]}>
                <GuardChangesProvider>
                    <Routes>
                        <Route
                            path="/orgs/:orgId/agents/:agentId/integrations"
                            element={<AgentIntegrations />}
                        />
                        <Route path="/orgs/:orgId/agents" element={<div>Tela de agentes</div>} />
                    </Routes>
                </GuardChangesProvider>
            </MemoryRouter>
        </I18nProvider>,
    );
}

async function chooseInMenu(
    user: ReturnType<typeof userEvent.setup>,
    trigger: string,
    action: string,
) {
    await user.click(await screen.findByRole("button", { name: trigger }));
    await user.click(await screen.findByRole("menuitem", { name: action }));
}

function serverWith(
    initial: Integration[],
    options: {
        onCreate?: () => { status: number; body?: unknown };
        onChange?: () => { status: number; body?: unknown };
        onQrcode?: () => { status: number; body?: unknown };
        onState?: () => { status: number; body?: unknown };
        onDisconnect?: (call: { headers: Record<string, string> }) => {
            status: number;
            body?: unknown;
        };
        onManifest?: (kind: string) => { status: number; body?: unknown } | undefined;
        connected?: boolean;
    } = {},
) {
    const state = { items: [...initial], opened: options.connected ?? false, pairings: 0 };
    const pathId = (url: string) => url.split(`${LIST}/`)[1]?.split("/")[0] ?? "";
    const server = new FakeServer()
        .respond("GET", "/manifests/", (call) => {
            const kind = call.url.split("/manifests/")[1] ?? "";
            const own = options.onManifest?.(kind);
            if (own) return own;
            const manifest = MANIFESTS[kind];
            return manifest
                ? { status: 200, body: manifest }
                : apiError(404, "not_found", `manifesto \`${kind}\` não encontrado`);
        })
        .respond("POST", "/whatsapp/qrcode", (call) => {
            if (options.onQrcode) return options.onQrcode();
            const id = pathId(call.url);
            const current = state.items.find((item) => item.id === id);
            if (!current) return apiError(404, "not_found", "integração não encontrada");
            if (state.opened) {
                state.items = state.items.map((item) =>
                    item.id === id ? { ...item, connection_state: "connected" } : item,
                );
                return {
                    status: 200,
                    body: {
                        integration_id: id,
                        instance: "loja",
                        state: "open",
                        connection_state: "connected",
                        qrcode: null,
                        pairing_code: null,
                    },
                };
            }
            state.pairings += 1;
            state.items = state.items.map((item) =>
                item.id === id ? { ...item, connection_state: "awaiting_scan" } : item,
            );
            return {
                status: 200,
                body: {
                    integration_id: id,
                    instance: "loja",
                    state: "connecting",
                    connection_state: "awaiting_scan",
                    qrcode: {
                        base64: `data:image/png;base64,QR-FALSO-${state.pairings}`,
                        code: "2@codigo-falso",
                        count: state.pairings,
                    },
                    expires_at: null,
                    pairing_code: "ABCD-1234",
                },
            };
        })
        .respond("GET", "/whatsapp/state", (call) => {
            if (options.onState) return options.onState();
            const id = pathId(call.url);
            const connection_state = state.opened ? "connected" : "disconnected";
            state.items = state.items.map((item) =>
                item.id === id ? { ...item, connection_state } : item,
            );
            return {
                status: 200,
                body: {
                    integration_id: id,
                    instance: "loja",
                    state: state.opened ? "open" : "close",
                    connection_state,
                },
            };
        })
        .respond("POST", "/whatsapp/disconnect", (call) => {
            if (options.onDisconnect) return options.onDisconnect(call);
            const id = pathId(call.url);
            state.opened = false;
            state.items = state.items.map((item) =>
                item.id === id ? { ...item, connection_state: "disconnected" } : item,
            );
            return {
                status: 200,
                body: {
                    integration_id: id,
                    instance: "loja",
                    connection_state: "disconnected",
                    disconnected: true,
                },
            };
        })
        .respond("PATCH", `${LIST}/`, (call) => {
            if (options.onChange) return options.onChange();
            const id = call.url.split(`${LIST}/`)[1] ?? "";
            const body = call.body as {
                status?: string;
                config_json?: Record<string, unknown>;
                secrets?: Record<string, string>;
            };
            const current = state.items.find((item) => item.id === id);
            if (!current) return apiError(404, "not_found", "integração não encontrada");
            const filled = body.secrets
                ? [
                      ...new Set([
                          ...(current.secrets_filled ?? []),
                          ...Object.keys(body.secrets),
                      ]),
                  ].filter((name) => (body.secrets![name] ?? "x") !== "")
                : (current.secrets_filled ?? []);
            const changed = {
                ...current,
                status: body.status ?? current.status,
                configuration: body.config_json ?? current.configuration ?? null,
                secrets_filled: filled,
                has_secret: filled.length > 0 || current.has_secret,
                version: current.version + 1,
            };
            state.items = state.items.map((item) => (item.id === id ? changed : item));
            return { status: 200, body: changed };
        })
        .respond("GET", `${LIST}/`, (call) => {
            const id = call.url.split(`${LIST}/`)[1] ?? "";
            const found = state.items.find((item) => item.id === id);
            return found
                ? { status: 200, body: found }
                : apiError(404, "not_found", "integração não encontrada");
        })
        .respond("DELETE", `${LIST}/`, (call) => {
            const id = call.url.split(`${LIST}/`)[1] ?? "";
            state.items = state.items.filter((item) => item.id !== id);
            return { status: 200, body: { deleted: true } };
        })
        .respond("POST", LIST, (call) => {
            if (options.onCreate) return options.onCreate();
            const body = call.body as {
                kind: string;
                status?: string;
                config_json?: Record<string, unknown>;
                secrets?: Record<string, string>;
            };
            const created = integration({
                id: "int_nova",
                kind: body.kind,
                status: body.status ?? "active",
                connection_state: "disconnected",
                configuration: body.config_json ?? null,
                secrets_filled: body.secrets ? Object.keys(body.secrets) : [],
                has_secret: !!body.secrets,
            });
            state.items = [...state.items, created];
            return { status: 201, body: created };
        })
        .respond("GET", LIST, () => ({
            status: 200,
            body: { items: state.items, next_cursor: null },
        }))
        .respond("GET", `/agents/${AGENT}`, { status: 200, body: AGENT_JSON })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Clínica Teste", status: "active", version: 1 },
        });
    return { server: server.install(), state };
}

describe("Aba Integrações", () => {
    it("lista tipo, situação, conexão e indica o segredo sem exibir o valor", async () => {
        serverWith([
            integration({ id: "int_1", has_secret: true, connection_state: "connected" }),
            integration({
                id: "int_2",
                kind: "eco",
                status: "inactive",
                connection_state: "awaiting_scan",
            }),
        ]);
        build();

        expect(await screen.findByText("whatsapp")).toBeInTheDocument();
        expect(screen.getByText("eco")).toBeInTheDocument();
        expect(screen.getAllByText("Ativa").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Inativa").length).toBeGreaterThan(0);
        expect(screen.getByText("gravado (não exibido)")).toBeInTheDocument();
        expect(screen.getByText("sem segredo")).toBeInTheDocument();
        expect(screen.getAllByText("Conectado").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Aguardando leitura do QR").length).toBeGreaterThan(0);
        expect(screen.getByText("Configuração pelo formulário do plugin")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Desconectar aparelho" })).toBeInTheDocument();
        expect(screen.getByText("WhatsApp: pareamento e conexão")).toBeInTheDocument();

        const table = screen.getByRole("table", { name: "Integrações do agente" });
        expect(within(table).getByRole("columnheader", { name: "Conexão" })).toBeInTheDocument();
        expect(
            within(table).getByRole("button", { name: "Ações de whatsapp (int_1)" }),
        ).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).not.toBeInTheDocument();
    });

    it("cria enviando só tipo e situação e mostra a integração na lista", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        expect(await screen.findByText("Nenhuma integração neste agente")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "whatsapp");
        await user.selectOptions(within(modal).getByLabelText(/Situação/), "inactive");
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        const send = server.callsFor("POST", LIST)[0]!;
        expect(send.body).toEqual({ kind: "whatsapp", status: "inactive" });
        expect(await screen.findByText("Integração whatsapp criada.")).toBeInTheDocument();
        expect(await screen.findByText("whatsapp")).toBeInTheDocument();
    });

    it("não chama a API quando o tipo está vazio", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        expect(
            await within(modal).findByText("informe o tipo da integração (por exemplo, whatsapp)"),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", LIST)).toHaveLength(0);
    });

    it("mostra o motivo real da API quando a criação é recusada", async () => {
        const user = userEvent.setup();
        serverWith([], {
            onCreate: () =>
                apiError(422, "manifest_unavailable", "configuração exige o manifesto", {
                    field: "kind",
                    reason: "tipo recusado pelo servidor",
                }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "whatsapp");
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        expect(await within(modal).findByText("tipo recusado pelo servidor")).toBeInTheDocument();
    });

    it("no 412 relê a versão, mantém a escolha e salva de novo na versão atual", async () => {
        const user = userEvent.setup();
        let first = true;
        const { server, state } = serverWith([integration({ id: "int_1", version: 1 })], {
            onChange: () => {
                if (first) {
                    first = false;
                    state.items = state.items.map((item) =>
                        item.id === "int_1" ? { ...item, version: 5 } : item,
                    );
                    return apiError(412, "version_conflict", "conflito de versão", {
                        current_version: 5,
                        expected_version: 1,
                    });
                }
                const current = state.items.find((item) => item.id === "int_1")!;
                const changed = { ...current, status: "inactive", version: current.version + 1 };
                state.items = state.items.map((item) =>
                    item.id === "int_1" ? changed : item,
                );
                return { status: 200, body: changed };
            },
        });
        build();

        await chooseInMenu(user, "Ações de whatsapp (int_1)", "Editar");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.selectOptions(within(modal).getByLabelText(/Situação/), "inactive");
        await user.click(within(modal).getByRole("button", { name: "Salvar alterações" }));

        expect(await within(modal).findByText(/Versão desatualizada/)).toBeInTheDocument();
        expect(within(modal).getByText(/agora na versão 5/)).toBeInTheDocument();
        expect(within(modal).getByLabelText(/Situação/)).toHaveValue("inactive");

        await user.click(within(modal).getByRole("button", { name: "Salvar alterações" }));

        await waitFor(() =>
            expect(server.callsFor("PATCH", `${LIST}/int_1`)).toHaveLength(2),
        );
        const second = server.callsFor("PATCH", `${LIST}/int_1`)[1]!;
        expect(second.headers["if-match"]).toBe("5");
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    });

    it("exclui com confirmação pelo tipo e sem force", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([integration({ id: "int_1" })]);
        build();

        await chooseInMenu(user, "Ações de whatsapp (int_1)", "Excluir");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        const confirmAction = within(modal).getByRole("button", { name: "Excluir integração" });
        expect(confirmAction).toBeDisabled();

        await user.type(within(modal).getByLabelText(/Digite whatsapp/), "whatsapp");
        expect(confirmAction).toBeEnabled();
        await user.click(confirmAction);

        await waitFor(() =>
            expect(server.callsFor("DELETE", `${LIST}/int_1`)).toHaveLength(1),
        );
        const deletion = server.callsFor("DELETE", `${LIST}/int_1`)[0]!;
        expect(deletion.url).not.toContain("force");
        expect(
            await screen.findByText("Nenhuma integração neste agente"),
        ).toBeInTheDocument();
    });
});

describe("Formulário do manifesto na integração (HR-44e)", () => {
    it("desenha o formulário do tipo a partir do manifesto, com obrigatório e segredo mascarado", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "eco");

        const sender = await within(modal).findByLabelText(/Nome do remetente/);
        expect(sender).toHaveValue("");
        expect(within(modal).getByText(/Configuração do plugin “Eco \(exemplo\)”/)).toBeInTheDocument();
        const token = within(modal).getByLabelText(/Token do canal/);
        expect(token).toHaveAttribute("type", "password");
        expect(token).toHaveValue("");
        expect(within(modal).getByLabelText(/Mode/)).toHaveValue("inverter");
        expect(sender).toBeRequired();
    });

    it("tipo sem manifesto avisa e cria só com tipo e situação", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "whatsapp");

        expect(await within(modal).findByText("Este tipo não tem formulário")).toBeInTheDocument();
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        expect(server.callsFor("POST", LIST)[0]!.body).toEqual({
            kind: "whatsapp",
            status: "active",
        });
    });

    it("envia config_json com os tipos do esquema e não manda segredo em branco", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "sms");
        await user.type(await within(modal).findByLabelText(/Remetente/), "5511999999999");
        await user.clear(within(modal).getByLabelText(/Attempts/));
        await user.type(within(modal).getByLabelText(/Attempts/), "4");
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        const send = server.callsFor("POST", LIST)[0]!;
        expect(send.body).toEqual({
            kind: "sms",
            status: "active",
            config_json: { sender: "5511999999999", attempts: 4 },
        });
    });

    it("manda o segredo digitado e o obrigatório é cobrado antes de chamar a API", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "eco");
        await user.type(await within(modal).findByLabelText(/Nome do remetente/), "Loja");
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        expect(await within(modal).findByText("informe o segredo")).toBeInTheDocument();
        expect(server.callsFor("POST", LIST)).toHaveLength(0);

        await user.type(within(modal).getByLabelText(/Token do canal/), "segredo-do-teste");
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        const send = server.callsFor("POST", LIST)[0]!;
        expect(send.body).toEqual({
            kind: "eco",
            status: "active",
            config_json: { mode: "inverter", sender: "Loja" },
            secrets: { token: "segredo-do-teste" },
        });
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        expect(screen.queryByText("segredo-do-teste")).not.toBeInTheDocument();
    });

    it("põe o erro de validação da API no campo que ela aponta", async () => {
        const user = userEvent.setup();
        serverWith([], {
            onCreate: () =>
                apiError(400, "validation_error", "configuração inválida", {
                    field: "config_json.sender",
                    reason: "precisa de pelo menos 3 caractere(s)",
                }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "eco");
        await user.type(await within(modal).findByLabelText(/Nome do remetente/), "Loja");
        await user.type(within(modal).getByLabelText(/Token do canal/), "chave");
        await user.click(within(modal).getByRole("button", { name: "Criar integração" }));

        expect(
            await within(modal).findByText("precisa de pelo menos 3 caractere(s)"),
        ).toBeInTheDocument();
        expect(within(modal).getByLabelText(/Nome do remetente/)).toHaveValue("Loja");
    });

    it("no 412 relê a versão e mantém configuração e segredo digitados nesta sessão", async () => {
        const user = userEvent.setup();
        let first = true;
        const { server, state } = serverWith(
            [
                integration({
                    id: "int_1",
                    kind: "eco",
                    version: 1,
                    has_secret: true,
                    configuration: { mode: "inverter", sender: "Antigo" },
                    secrets_filled: ["token"],
                }),
            ],
            {
                onChange: () => {
                    if (first) {
                        first = false;
                        state.items = state.items.map((item) =>
                            item.id === "int_1" ? { ...item, version: 5 } : item,
                        );
                        return apiError(412, "version_conflict", "conflito de versão", {
                            current_version: 5,
                            expected_version: 1,
                        });
                    }
                    const current = state.items.find((item) => item.id === "int_1")!;
                    const changed = { ...current, version: current.version + 1 };
                    state.items = state.items.map((item) =>
                        item.id === "int_1" ? changed : item,
                    );
                    return { status: 200, body: changed };
                },
            },
        );
        build();

        await chooseInMenu(user, "Ações de eco (int_1)", "Editar");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        const sender = await within(modal).findByLabelText(/Nome do remetente/);
        expect(sender).toHaveValue("Antigo");
        await user.clear(sender);
        await user.type(sender, "Novo remetente");
        await user.type(within(modal).getByLabelText(/Token do canal/), "chave-nova");
        await user.click(within(modal).getByRole("button", { name: "Salvar alterações" }));

        expect(await within(modal).findByText(/Versão desatualizada/)).toBeInTheDocument();
        expect(within(modal).getByText(/agora na versão 5/)).toBeInTheDocument();
        expect(within(modal).getByLabelText(/Nome do remetente/)).toHaveValue("Novo remetente");
        expect(within(modal).getByLabelText(/Token do canal/)).toHaveValue("chave-nova");

        await user.click(within(modal).getByRole("button", { name: "Salvar alterações" }));
        await waitFor(() =>
            expect(server.callsFor("PATCH", `${LIST}/int_1`)).toHaveLength(2),
        );
        const second = server.callsFor("PATCH", `${LIST}/int_1`)[1]!;
        expect(second.headers["if-match"]).toBe("5");
        expect(second.body).toEqual({
            status: "active",
            config_json: { mode: "inverter", sender: "Novo remetente" },
            secrets: { token: "chave-nova" },
        });
    });

    it("segredos_preenchidos null diz que há segredo ilegível e cobra regravar", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([
            integration({
                id: "int_1",
                kind: "eco",
                has_secret: true,
                configuration: { mode: "inverter", sender: "Loja" },
                secrets_filled: null,
            }),
        ]);
        build();

        await chooseInMenu(user, "Ações de eco (int_1)", "Editar");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();

        expect(
            await within(modal).findByText(/a chave de criptografia atual do servidor não consegue lê-lo/),
        ).toBeInTheDocument();
        expect(within(modal).getByText(/A tela não sabe qual segredo está gravado/)).toBeInTheDocument();

        await user.click(within(modal).getByRole("button", { name: "Salvar alterações" }));
        expect(await within(modal).findByText("informe o segredo")).toBeInTheDocument();
        expect(server.callsFor("PATCH", `${LIST}/int_1`)).toHaveLength(0);
    });

    it("plugin que não respondeu ao handshake explica e não deixa salvar", async () => {
        const user = userEvent.setup();
        serverWith([], {
            onManifest: () => ({
                status: 503,
                body: {
                    code: "manifest_unavailable",
                    message: "o plugin deste tipo não respondeu ao handshake",
                    details: { kind: "eco" },
                },
            }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Criar primeira integração" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Tipo da integração/), "eco");

        expect(
            await within(modal).findByText(/não respondeu ao handshake/),
        ).toBeInTheDocument();
        expect(within(modal).getByText(/código: manifest_unavailable/)).toBeInTheDocument();
        expect(within(modal).getByRole("button", { name: "Criar integração" })).toBeDisabled();
    });
});

describe("Painel do WhatsApp (HR-44d)", () => {
    it("gera o QR com If-Match, desenha o base64 e mostra a rodada e o código de pareamento", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([
            integration({ id: "int_1", connection_state: "disconnected" }),
        ]);
        build();

        await user.click(await screen.findByRole("button", { name: "Conectar / gerar QR" }));

        const image = await screen.findByRole("img", { name: "QR de pareamento do WhatsApp" });
        expect(image).toHaveAttribute("src", "data:image/png;base64,QR-FALSO-1");
        expect(screen.getByText("ABCD-1234")).toBeInTheDocument();
        expect(screen.getByText("rodada 1 do QR")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Gerar outro QR" })).toBeInTheDocument();

        const calls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(calls).toHaveLength(1);
        expect(calls[0]!.headers["if-match"]).toBe("1");
        expect(calls[0]!.raw).toBeUndefined();
    });

    it("pareia por número quando o operador digita e recusa número fora do formato", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([
            integration({ id: "int_1", connection_state: "disconnected" }),
        ]);
        build();

        const field = await screen.findByLabelText(/Número do WhatsApp/);
        await user.type(field, "119");
        await user.click(screen.getByRole("button", { name: "Conectar / gerar QR" }));
        expect(
            await screen.findByText("use só dígitos, com DDI e DDD (ex.: 5511999998888)"),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", "/whatsapp/qrcode")).toHaveLength(0);

        await user.clear(field);
        await user.type(field, "5511999998888");
        await user.click(screen.getByRole("button", { name: "Conectar / gerar QR" }));
        await waitFor(() =>
            expect(server.callsFor("POST", "/whatsapp/qrcode")).toHaveLength(1),
        );
        expect(server.callsFor("POST", "/whatsapp/qrcode")[0]!.body).toEqual({
            number: "5511999998888",
        });
    });

    it("mostra “aparelho conectado” sem QR quando o aparelho já está pareado", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", connection_state: "connected" })], {
            connected: true,
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Conectar / gerar QR" }));

        expect(await screen.findByText("Aparelho conectado")).toBeInTheDocument();
        expect(
            screen.queryByRole("img", { name: "QR de pareamento do WhatsApp" }),
        ).not.toBeInTheDocument();
    });

    it("explica o 409 whatsapp_nao_configurado sem quebrar a aba", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", connection_state: "disconnected" })], {
            onQrcode: () => ({
                status: 409,
                body: {
                    code: "whatsapp_not_configured",
                    message:
                        "esta integração não tem instância da Evolution declarada na configuração do servidor",
                    details: { integration_id: "int_1" },
                },
            }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Conectar / gerar QR" }));

        expect(
            await screen.findByText(/não tem instância da Evolution declarada/),
        ).toBeInTheDocument();
        expect(
            screen.getByText(/ainda não tem uma instância da Evolution declarada/),
        ).toBeInTheDocument();
        expect(screen.getByText("código: whatsapp_not_configured")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Verificar estado" })).toBeInTheDocument();
        expect(screen.getAllByText("whatsapp").length).toBeGreaterThan(0);
    });

    it("mostra o 503 evolution_indisponivel com a dica e mantém a aba usável", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", connection_state: "disconnected" })], {
            onState: () => ({
                status: 503,
                body: {
                    code: "evolution_unavailable",
                    message:
                        "o servidor não tem como falar com a Evolution: falta `EVOLUTION_API_KEY` no ambiente",
                    details: null,
                },
            }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Verificar estado" }));

        expect(await screen.findByText(/falta `EVOLUTION\_API\_KEY` no ambiente/)).toBeInTheDocument();
        expect(
            screen.getByText(/está sem a chave da Evolution ou o serviço está fora do ar/),
        ).toBeInTheDocument();
        expect(screen.getByText("código: evolution_unavailable")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Desconectar aparelho" })).toBeInTheDocument();
    });

    it("atualiza o estado ao vivo ao verificar e mostra o valor na lista", async () => {
        const user = userEvent.setup();
        const { state, server } = serverWith([
            integration({ id: "int_1", connection_state: "disconnected" }),
        ]);
        build();

        expect((await screen.findAllByText("Desconectado")).length).toBeGreaterThan(0);
        state.opened = true;
        await user.click(screen.getByRole("button", { name: "Verificar estado" }));

        await waitFor(() =>
            expect(screen.getAllByText("Conectado").length).toBeGreaterThan(0),
        );
        expect(screen.getByText("Estado ao vivo: conectado.")).toBeInTheDocument();
        expect(server.callsFor("GET", "/whatsapp/state")).toHaveLength(1);
    });

    it("desconecta com confirmação, manda If-Match e devolve o foco ao disparador", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([integration({ id: "int_1", version: 3 })], {
            connected: true,
        });
        build();

        const disparador = await screen.findByRole("button", { name: "Desconectar aparelho" });
        await user.click(disparador);
        await screen.findByRole("dialog");
        await waitForModalFocus();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        expect(disparador).toHaveFocus();

        await user.click(disparador);
        const confirmation = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(confirmation).getByRole("button", { name: "Desconectar" }));

        expect(
            await screen.findByText(/Aparelho desconectado\. A integração continua cadastrada/),
        ).toBeInTheDocument();
        const calls = server.callsFor("POST", "/whatsapp/disconnect");
        expect(calls).toHaveLength(1);
        expect(calls[0]!.headers["if-match"]).toBe("3");
        expect(screen.getAllByText("Desconectado").length).toBeGreaterThan(0);
        expect(
            screen.queryByRole("img", { name: "QR de pareamento do WhatsApp" }),
        ).not.toBeInTheDocument();
    });

    it("no 412 do disconnect relê a versão e mantém o painel usável", async () => {
        const user = userEvent.setup();
        let first = true;
        const { server, state } = serverWith([integration({ id: "int_1", version: 1 })], {
            connected: true,
            onDisconnect: () => {
                if (first) {
                    first = false;
                    state.items = state.items.map((item) =>
                        item.id === "int_1" ? { ...item, version: 5 } : item,
                    );
                    return {
                        status: 412,
                        body: {
                            code: "version_conflict",
                            message: "conflito de versão",
                            details: { current_version: 5, expected_version: 1 },
                        },
                    };
                }
                state.opened = false;
                state.items = state.items.map((item) =>
                    item.id === "int_1"
                        ? { ...item, connection_state: "disconnected", version: 6 }
                        : item,
                );
                return {
                    status: 200,
                    body: {
                        integration_id: "int_1",
                        instance: "loja",
                        connection_state: "disconnected",
                        disconnected: true,
                    },
                };
            },
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Desconectar aparelho" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(modal).getByRole("button", { name: "Desconectar" }));

        expect(await screen.findByText(/Outra pessoa alterou esta integração/)).toBeInTheDocument();
        expect(screen.getByText(/agora na versão 5/)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Desconectar aparelho" }));
        const second = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(second).getByRole("button", { name: "Desconectar" }));

        await waitFor(() =>
            expect(server.callsFor("POST", "/whatsapp/disconnect")).toHaveLength(2),
        );
        expect(
            server.callsFor("POST", "/whatsapp/disconnect")[1]!.headers["if-match"],
        ).toBe("5");
    });

    it("traduz tabela, painel do WhatsApp e modal ao alternar para en-US", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", kind: "whatsapp", connection_state: "disconnected" })]);
        build();

        expect(await screen.findByRole("table", { name: "Integrações do agente" })).toBeInTheDocument();

        act(() => {
            setLocale("en-US");
        });

        expect(await screen.findByRole("table", { name: "Agent integrations" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New integration" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Connect / generate QR" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Check state" })).toBeInTheDocument();
        expect(screen.getByText("1 integration")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "New integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        expect(within(modal).getByText("New integration")).toBeInTheDocument();
        expect(within(modal).getByRole("button", { name: "Create integration" })).toBeInTheDocument();
        setLocale("pt-BR");
    });
});
