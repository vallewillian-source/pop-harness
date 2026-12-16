import { beforeEach, describe, expect, it, vi } from "vitest";

const STORAGE_KEY = "poph-console.locale";

function flattenCatalog(catalog: CatalogShape): Map<string, string> {
    const flat = new Map<string, string>();
    for (const [domain, entries] of Object.entries(catalog)) {
        for (const [name, value] of Object.entries(entries)) {
            flat.set(`${domain}.${name}`, value);
        }
    }
    return flat;
}

type CatalogShape = Record<string, Record<string, string>>;

function placeholders(template: string): string[] {
    return [...template.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? "").sort();
}

function stubLanguages(tags: string[]): void {
    Object.defineProperty(window.navigator, "languages", {
        value: tags,
        configurable: true,
    });
    Object.defineProperty(window.navigator, "language", {
        value: tags[0] ?? "",
        configurable: true,
    });
}

beforeEach(() => {
    window.localStorage.clear();
    vi.resetModules();
    stubLanguages(["en-US"]);
    document.documentElement.lang = "";
    document.title = "";
});

describe("locale store", () => {
    it("falls back to en-US when nothing is stored and the browser matches neither pt nor en", async () => {
        stubLanguages(["fr-FR", "de-DE"]);
        const { getLocale } = await import("./index");

        expect(getLocale()).toBe("en-US");
        expect(document.documentElement.lang).toBe("en-US");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    });

    it("resolves pt-BR from the browser languages without persisting", async () => {
        stubLanguages(["pt-BR", "en-US"]);
        const { getLocale, hasExplicitLocale } = await import("./index");

        expect(getLocale()).toBe("pt-BR");
        expect(document.documentElement.lang).toBe("pt-BR");
        expect(hasExplicitLocale()).toBe(false);
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    });

    it("resolves en-US from the first matching browser tag and skips other languages", async () => {
        stubLanguages(["fr-FR", "en-GB", "pt-BR"]);
        const { getLocale } = await import("./index");

        expect(getLocale()).toBe("en-US");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    });

    it("resolves pt-BR from a later pt tag when earlier tags match neither", async () => {
        stubLanguages(["fr-FR", "pt-PT"]);
        const { getLocale } = await import("./index");

        expect(getLocale()).toBe("pt-BR");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    });

    it("prefers the stored choice over the browser languages", async () => {
        stubLanguages(["pt-BR"]);
        window.localStorage.setItem(STORAGE_KEY, "en-US");
        const { getLocale, hasExplicitLocale } = await import("./index");

        expect(getLocale()).toBe("en-US");
        expect(hasExplicitLocale()).toBe(true);
    });

    it("applies a valid server default without persisting when there is no explicit choice", async () => {
        stubLanguages(["en-US"]);
        const { applyServerLocale, getLocale } = await import("./index");

        expect(applyServerLocale("pt-BR")).toBe(true);

        expect(getLocale()).toBe("pt-BR");
        expect(document.documentElement.lang).toBe("pt-BR");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    });

    it("does not let a server default override a stored choice", async () => {
        window.localStorage.setItem(STORAGE_KEY, "en-US");
        const { applyServerLocale, getLocale } = await import("./index");

        expect(applyServerLocale("pt-BR")).toBe(false);
        expect(getLocale()).toBe("en-US");
    });

    it("does not let a server default override a toggle choice", async () => {
        const { applyServerLocale, getLocale, setLocale } = await import("./index");

        setLocale("en-US");

        expect(applyServerLocale("pt-BR")).toBe(false);
        expect(getLocale()).toBe("en-US");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBe("en-US");
    });

    it("ignores an invalid or empty server default", async () => {
        const { applyServerLocale, getLocale } = await import("./index");

        expect(applyServerLocale("fr-FR")).toBe(false);
        expect(applyServerLocale("")).toBe(false);
        expect(applyServerLocale(undefined)).toBe(false);
        expect(applyServerLocale(null)).toBe(false);
        expect(getLocale()).toBe("en-US");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    });

    it("persists only the toggle choice so it wins after a reload", async () => {
        stubLanguages(["pt-BR"]);
        const first = await import("./index");

        expect(first.getLocale()).toBe("pt-BR");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();

        first.setLocale("en-US");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBe("en-US");

        vi.resetModules();
        const reloaded = await import("./index");
        expect(reloaded.getLocale()).toBe("en-US");
        expect(reloaded.hasExplicitLocale()).toBe(true);
    });

    it("switches to en-US, persists the choice and updates the document", async () => {
        const { getLocale, setLocale, translate } = await import("./index");

        setLocale("en-US");

        expect(getLocale()).toBe("en-US");
        expect(window.localStorage.getItem(STORAGE_KEY)).toBe("en-US");
        expect(document.documentElement.lang).toBe("en-US");
        expect(translate("client.httpError", { status: 503 })).toBe("the API responded 503");
    });

    it("reads the stored locale on load", async () => {
        window.localStorage.setItem(STORAGE_KEY, "en-US");

        const { getLocale } = await import("./index");

        expect(getLocale()).toBe("en-US");
        expect(document.documentElement.lang).toBe("en-US");
    });

    it("ignores an invalid stored locale", async () => {
        window.localStorage.setItem(STORAGE_KEY, "fr-FR");

        const { getLocale } = await import("./index");

        expect(getLocale()).toBe("en-US");
    });

    it("notifies subscribers once per locale change", async () => {
        const { setLocale, getLocale, useLocale } = await import("./index");
        const counts: string[] = [];
        const Probe = () => {
            counts.push(useLocale());
            return null;
        };
        const { createElement } = await import("react");
        const { act, render } = await import("@testing-library/react");
        render(createElement(Probe));

        act(() => setLocale("pt-BR"));
        act(() => setLocale("pt-BR"));
        act(() => setLocale("en-US"));

        expect(getLocale()).toBe("en-US");
        expect(counts).toEqual(["en-US", "pt-BR", "en-US"]);
    });
});

describe("translate", () => {
    it("interpolates parameters and keeps unknown placeholders", async () => {
        const { translate } = await import("./index");

        expect(translate("client.networkError", { reason: "offline" })).toBe(
            "could not reach the POP Harness instance (offline)",
        );
        expect(translate("client.networkError")).toContain("{reason}");
    });

    it("translates the same key in both locales", async () => {
        const { setLocale, translate } = await import("./index");
        const { ptBR } = await import("./catalog");

        expect(translate("client.healthError", { status: 500 })).toBe(
            "the instance responded 500",
        );

        setLocale("pt-BR");

        expect(translate("client.healthError", { status: 500 })).toBe(
            ptBR.client.healthError.replace("{status}", "500"),
        );
    });
});

describe("formatters", () => {
    const instant = new Date(2026, 10, 24, 15, 30, 0);

    it("formats in pt-BR", async () => {
        const { setLocale } = await import("./index");
        const { formatCurrency, formatDate, formatDateTime, formatNumber, formatTime } =
            await import("./format");

        setLocale("pt-BR");

        expect(formatDate(instant)).toBe("24/11/2026");
        expect(formatTime(instant)).toBe("15:30");
        expect(formatDateTime(instant)).toContain("24/11/2026");
        expect(formatNumber(1234.56)).toBe("1.234,56");
        expect(formatCurrency(1234.56)).toContain("1.234,56");
    });

    it("formats in en-US", async () => {
        const { setLocale } = await import("./index");
        const { formatCurrency, formatDate, formatDateTime, formatNumber, formatTime } =
            await import("./format");

        setLocale("en-US");

        expect(formatDate(instant)).toBe("11/24/2026");
        expect(formatTime(instant)).toMatch(/^03:30/);
        expect(formatDateTime(instant)).toContain("11/24/2026");
        expect(formatNumber(1234.56)).toBe("1,234.56");
        expect(formatCurrency(1234.56)).toContain("1,234.56");
    });
});

describe("mounted shell", () => {
    it("switches Shell, Topbar and Rail in place from the LanguageSwitcher", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify({
                token: "pophg_teste",
                "scope": "global",
                orgs: [{ id: "org_1", name: "Loja Antiga", slug: "loja-antiga", status: "active" }],
            }),
        );
        const { FakeServer } = await import("../testing/server");
        new FakeServer()["respond"]("GET", "/healthz", {
                status: 200,
                "body": {
                    status: "ok",
                    version: "0.4.2",
                    uptime_seconds: 10,
                    databases: { harness: 1, rag: 1 },
                },
            })["install"]();

        const { createElement } = await import("react");
        const { act, render, screen } = await import("@testing-library/react");
        const { default: userEvent } = await import("@testing-library/user-event");
        const { MemoryRouter } = await import("react-router-dom");
        const { SessionProvider } = await import("../session/Session");
        const { "GuardChangesProvider": ChangeGuardProvider } = await import("../components/GuardChanges");
        const { Shell } = await import("../components/Shell");
        const { setLocale, translate } = await import("./index");

        const user = userEvent.setup();
        render(
            createElement(
                MemoryRouter,
                { initialEntries: ["/orgs"] },
                createElement(
                    SessionProvider,
                    null,
                    createElement(
                        ChangeGuardProvider,
                        null,
                        createElement(Shell, null, createElement("p", null, "content")),
                    ),
                ),
            ),
        );

        expect(await screen.findByText("SYSTEM")).toBeInTheDocument();
        expect(screen.getByText("Instance health")).toBeInTheDocument();
        expect(screen.getByText("Global token")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Sign out of Console" })).toBeInTheDocument();

        await user.click(
            screen.getByRole("button", {
                name: `PT — ${translate("common.languagePortuguese")}`,
            }),
        );

        expect(screen.getByText(translate("navigation.groupSystem"))).toBeInTheDocument();
        expect(screen.getByText(translate("navigation.instanceHealth"))).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("shell.signOutLabel") }),
        ).toBeInTheDocument();
        expect(window.localStorage.getItem(STORAGE_KEY)).toBe("pt-BR");
        expect(document.documentElement.lang).toBe("pt-BR");

        await user.click(
            screen.getByRole("button", { name: `EN — ${translate("common.languageEnglish")}` }),
        );

        expect(screen.getByText("SYSTEM")).toBeInTheDocument();
        expect(screen.getByText("Instance health")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Sign out of Console" })).toBeInTheDocument();
        expect(window.localStorage.getItem(STORAGE_KEY)).toBe("en-US");
        expect(document.documentElement.lang).toBe("en-US");

        act(() => setLocale("pt-BR"));

        expect(screen.getByText(translate("navigation.groupSystem"))).toBeInTheDocument();

        window.sessionStorage.removeItem("poph-console.sessao");
    });
});

describe("catalog parity", () => {
    it("has the same keys, no empty value and the same placeholders in both locales", async () => {
        const { enUS, ptBR } = await import("./catalog");

        const flatPt = flattenCatalog(ptBR);
        const flatEn = flattenCatalog(enUS);

        expect([...flatEn.keys()].sort()).toEqual([...flatPt.keys()].sort());

        for (const [key, value] of flatPt) {
            const translated = flatEn.get(key) ?? "";
            expect(value.trim(), key).not.toBe("");
            expect(translated.trim(), key).not.toBe("");
            expect(placeholders(translated), key).toEqual(placeholders(value));
        }
    });

    it("covers every catalog domain", async () => {
        const { ptBR } = await import("./catalog");

        expect(Object.keys(ptBR)).toHaveLength(49);
    });

    it("mirrors every domain without orphan or empty keys", async () => {
        const { enUS, ptBR } = await import("./catalog");
        const domains = Object.keys(ptBR) as (keyof typeof ptBR)[];

        expect(Object.keys(enUS).sort()).toEqual([...domains].map(String).sort());

        for (const domain of domains) {
            const source = ptBR[domain] as Record<string, string>;
            const target = enUS[domain] as Record<string, string>;
            const names = Object.keys(source).sort();

            expect(Object.keys(target).sort(), domain).toEqual(names);

            for (const name of names) {
                const key = `${String(domain)}.${name}`;
                expect(source[name]?.trim(), key).not.toBe("");
                expect(target[name]?.trim(), key).not.toBe("");
            }
        }
    });
});
