import { act, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLocale } from "../i18n";
import { UiConfigProvider } from "./UiConfigProvider";
import { DEFAULT_UI_CONFIG } from "./config";
import {
    buildDocumentTitle,
    setUnreadMineCount,
    titlePartsFor,
    useDocumentTitle,
} from "./documentTitle";

function Probe() {
    useDocumentTitle();
    return null;
}

function mount(path: string, product = "Acme Ops") {
    return render(
        <UiConfigProvider initialConfig={{ ...DEFAULT_UI_CONFIG, product_name: product }}>
            <MemoryRouter initialEntries={[path]}>
                <Probe />
            </MemoryRouter>
        </UiConfigProvider>,
    );
}

beforeEach(() => {
    setLocale("pt-BR");
    setUnreadMineCount(0);
});

afterEach(() => {
    setLocale("en-US");
    setUnreadMineCount(0);
    document.title = "";
});

describe("buildDocumentTitle", () => {
    it.each([
        ["/orgs/o1/inicio", "Início · Acme"],
        ["/orgs/o1", "Início · Acme"],
        ["/orgs", "Empresas · Acme"],
        ["/orgs/o1/inbox", "Atendimentos · Acme"],
        ["/orgs/o1/inbox/c9", "Conversa · Atendimentos · Acme"],
        ["/orgs/o1/inbox/internal", "Conversas internas · Acme"],
        ["/orgs/o1/inbox/internal/c9", "Conversa interna · Conversas internas · Acme"],
        ["/orgs/o1/channels", "Canais · Acme"],
        ["/orgs/o1/channels/whatsapp/connect", "Conectar WhatsApp · Canais · Acme"],
        ["/orgs/o1/agents", "Assistentes · Acme"],
        ["/orgs/o1/agents/new", "Novo assistente · Assistentes · Acme"],
        ["/orgs/o1/agents/a1/instructions", "Como ele fala · Assistentes · Acme"],
        ["/orgs/o1/agents/a1/avancado", "Ajustes avançados · Assistentes · Acme"],
        ["/orgs/o1/empresa/ia", "Empresa · Acme"],
        ["/orgs/o1/departamentos", "Departamentos · Acme"],
        ["/orgs/o1/equipe", "Departamentos · Acme"],
        ["/orgs/o1/structure", "Departamentos · Acme"],
        ["/orgs/o1/usuarios", "Equipe · Acme"],
        ["/orgs/o1/knowledge", "Base de conhecimento · Acme"],
        ["/orgs/o1/contacts", "Contatos · Acme"],
        ["/orgs/o1/products/categories", "Catálogo · Acme"],
        ["/login", "Entrar · Acme"],
        ["/qualquer-coisa", "Console · Acme"],
    ])("%s → %s", (path, title) => {
        expect(buildDocumentTitle(path, "Acme")).toBe(title);
    });

    it("uses English when the language is English", () => {
        setLocale("en-US");
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme")).toBe("Customer service · Acme");
        expect(buildDocumentTitle("/orgs/o1/agents/new", "Acme")).toBe(
            "New assistant · Assistants · Acme",
        );
    });

    it("leaves unknown routes without parts", () => {
        expect(titlePartsFor("/orgs/o1/nada")).toBeNull();
    });

    it("prefixes the unread count when positive", () => {
        setLocale("en-US");
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme", 1)).toBe(
            "(1) Customer service · Acme",
        );
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme", 12)).toBe(
            "(12) Customer service · Acme",
        );
        expect(buildDocumentTitle("/orgs/o1/inbox/c9", "Acme", 3)).toBe(
            "(3) Conversation · Customer service · Acme",
        );
    });

    it("keeps the title unchanged for zero, undefined, negative or invalid counts", () => {
        setLocale("en-US");
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme", 0)).toBe("Customer service · Acme");
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme")).toBe("Customer service · Acme");
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme", -4)).toBe("Customer service · Acme");
        expect(buildDocumentTitle("/orgs/o1/inbox", "Acme", Number("x"))).toBe(
            "Customer service · Acme",
        );
    });
});

describe("useDocumentTitle", () => {
    it("sets the title from the route and the instance name", () => {
        mount("/orgs/o1/channels");
        expect(document.title).toBe("Canais · Acme Ops");
    });

    it("follows a language change", () => {
        mount("/orgs/o1/channels");
        act(() => setLocale("en-US"));
        expect(document.title).toBe("Channels · Acme Ops");
    });

    it("follows the unread count shared by the shell", () => {
        const base = buildDocumentTitle("/orgs/o1/channels", "Acme Ops");
        mount("/orgs/o1/channels");
        expect(document.title).toBe(base);

        act(() => setUnreadMineCount(2));
        expect(document.title).toBe(`(2) ${base}`);

        act(() => setUnreadMineCount(0));
        expect(document.title).toBe(base);
    });
});
