import { afterEach, describe, expect, it } from "vitest";
import { ptBR } from "./catalog";
import { setLocale, translate } from "./index";

afterEach(() => setLocale("en-US"));

describe("first-run copy", () => {
    it("keeps the contacts and setup namespaces registered in both catalogs", async () => {
        const { enUS, ptBR } = await import("./catalog");
        expect(Object.keys(ptBR)).toEqual(expect.arrayContaining(["contacts", "setup"]));
        expect(Object.keys(enUS)).toEqual(expect.arrayContaining(["contacts", "setup"]));
    });

    it("shows the token help in both locales", () => {
        setLocale("en-US");
        expect(translate("login.tokenInstallHint")).toBe(
            "On a new server, read it with the command shown in the server log.",
        );
        setLocale("pt-BR");
        expect(translate("login.tokenInstallHint")).toBe(ptBR.login.tokenInstallHint);
        expect(ptBR.login.tokenInstallHint).not.toBe(
            "On a new server, read it with the command shown in the server log.",
        );
    });

    it("carries the PRD connection, test, applying and example texts", () => {
        setLocale("en-US");
        expect(translate("setup.connectTitle")).toBe("Connect a model");
        expect(translate("setup.connectSubtitle")).toBe(
            "The assistant needs a language model to answer. Use a provider or a model on your own server.",
        );
        expect(translate("setup.testOkTool")).toBe("The model answered and can use tools.");
        expect(translate("setup.testOkNoTool")).toBe(
            "The model answered but did not call the tool. Lookups in the knowledge base may fail. Try another model.",
        );
        expect(translate("setup.testNoConnection")).toBe(
            "No answer from this address. From a container, 127.0.0.1 is the container itself.",
        );
        expect(translate("setup.applying")).toBe(
            "Applying the change. The server restarts in a few seconds.",
        );
        expect(translate("setup.exampleAction")).toBe("Try the example company");
        expect(translate("setup.exampleBody")).toBe(
            "A fictional store with an assistant, articles and products. You can delete it at any time.",
        );
        expect(translate("setup.scratchAction")).toBe("Start from scratch");
        setLocale("pt-BR");
        expect(translate("setup.connectTitle")).toBe(ptBR.setup.connectTitle);
        expect(translate("setup.applying")).toBe(ptBR.setup.applying);
        expect(ptBR.setup.applying).not.toBe(
            "Applying the change. The server restarts in a few seconds.",
        );
    });
});
