import { act, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLocale } from "../i18n";
import { UiConfigProvider } from "./UiConfigProvider";
import { DEFAULT_UI_CONFIG } from "./config";
import { buildDocumentTitle, titlePartsFor, useDocumentTitle } from "./documentTitle";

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
});

afterEach(() => {
    setLocale("en-US");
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
});
