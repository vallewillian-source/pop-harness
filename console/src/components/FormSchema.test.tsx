
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { I18nProvider, setLocale } from "../i18n";

afterEach(() => {
    setLocale("pt-BR");
});
import {
    FormSchema,
    fieldsSchema,
    validateValuesSchema,
    valuesInitials,
    type SchemaObject,
    type ValuesSchema,
} from "../components/FormSchema";

const SCHEMA_ECO: SchemaObject = {
    type: "object",
    properties: {
        mode: {
            type: "string",
            enum: ["inverter"],
            default: "inverter",
            description: "O eco só tem o modo que inverte o texto.",
        },
    },
};

const SCHEMA_PLUGIN: SchemaObject = {
    type: "object",
    properties: {
        endpoint: { type: "string", description: "URL do serviço do plugin." },
        attempts: { type: "integer", minimum: 1, maximum: 5, default: 3 },
        notify: { type: "boolean", default: false },
    },
    required: ["endpoint"],
};
const SECRETS_PLUGIN: SchemaObject = {
    type: "object",
    properties: {
        api_key: { type: "string", title: "Chave da API", description: "Credencial do plugin." },
    },
    required: ["api_key"],
};

function FormTest({
    configuration,
    secrets = null,
    iniciais,
}: {
    configuration: SchemaObject;
    secrets?: SchemaObject | null;
    iniciais?: ValuesSchema;
}) {
    const [values, setValues] = useState<ValuesSchema>(
        iniciais ?? valuesInitials(configuration, secrets),
    );
    return (
        <FormSchema
            configuration={configuration}
            secrets={secrets}
            values={values}
            idPrefix="teste"
            onChange={(name, value) => setValues((current) => ({ ...current, [name]: value }))}
        />
    );
}

describe("FormularioEsquema", () => {
    it("desenha o esquema do plugin de exemplo sem código por integração", () => {
        render(<FormTest configuration={SCHEMA_ECO} />);

        expect(screen.getByLabelText(/Mode/)).toHaveValue("inverter");
        expect(screen.getByText("O eco só tem o modo que inverte o texto.")).toBeInTheDocument();
        expect(valuesInitials(SCHEMA_ECO, null)).toEqual({ mode: "inverter" });
    });

    it("separa configuração pública de segredo, e o segredo é campo de senha", async () => {
        const user = userEvent.setup();
        render(<FormTest configuration={SCHEMA_PLUGIN} secrets={SECRETS_PLUGIN} />);

        const key = screen.getByLabelText(/Chave da API/);
        expect(key).toHaveAttribute("type", "password");
        expect(key).toHaveValue("");

        await user.type(key, "segredo-do-teste");
        expect(screen.queryByText("segredo-do-teste")).not.toBeInTheDocument();

        const fields = fieldsSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN);
        expect(fields.map((field) => [field.name, field.secret])).toEqual([
            ["endpoint", false],
            ["attempts", false],
            ["notify", false],
            ["api_key", true],
        ]);
    });

    it("exige o campo obrigatório e o segredo obrigatório antes de enviar", () => {
        const errors = validateValuesSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN, {
            endpoint: "",
            attempts: 3,
            notify: false,
            api_key: "",
        });

        expect(errors["endpoint"]).toBe("campo obrigatório");
        expect(errors["api_key"]).toBe("informe o segredo");

        const completos = validateValuesSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN, {
            endpoint: "https://plugin.exemplo",
            attempts: 3,
            notify: false,
            api_key: "chave",
        });
        expect(completos).toEqual({});
    });

    it("um esquema novo gera o formulário sem tocar no Console", async () => {
        const user = userEvent.setup();
        const schemaSms: SchemaObject = {
            type: "object",
            properties: {
                sender: { type: "string", title: "Remetente", description: "Número que envia." },
                prioridade: { type: "string", enum: ["normal", "alta"], default: "normal" },
                copy: { type: "boolean", title: "Enviar cópia ao operador" },
            },
            required: ["sender"],
        };
        render(<FormTest configuration={schemaSms} />);

        await user.type(screen.getByLabelText(/Remetente/), "5511999999999");
        await user.selectOptions(screen.getByLabelText("Prioridade"), "alta");
        await user.click(screen.getByLabelText("Enviar cópia ao operador"));

        expect(screen.getByLabelText(/Remetente/)).toHaveValue("5511999999999");
        expect(screen.getByLabelText("Prioridade")).toHaveValue("alta");
        expect(screen.getByLabelText("Enviar cópia ao operador")).toBeChecked();
    });

    it("recusa valor fora do enum e número fora da faixa", () => {
        const outsideEnum = validateValuesSchema(SCHEMA_ECO, null, { mode: "outro" });
        expect(outsideEnum["mode"]).toContain("use um destes valores: inverter");

        const outsideRange = validateValuesSchema(SCHEMA_PLUGIN, null, {
            endpoint: "https://plugin.exemplo",
            attempts: 9,
        });
        expect(outsideRange["attempts"]).toBe("o máximo é 5");

        const fracionado = validateValuesSchema(SCHEMA_PLUGIN, null, {
            endpoint: "https://plugin.exemplo",
            attempts: 2.5,
        });
        expect(fracionado["attempts"]).toBe("informe um número inteiro");
    });

    it("desenha booleano como caixa e avisa quando o esquema não tem campo", async () => {
        const user = userEvent.setup();
        render(<FormTest configuration={SCHEMA_PLUGIN} iniciais={{ endpoint: "", notify: false }} />);

        const notify = screen.getByLabelText("Notify");
        expect(notify).not.toBeChecked();
        await user.click(notify);
        expect(notify).toBeChecked();

        render(<FormTest configuration={{ type: "object", properties: {} }} />);
        expect(
            screen.getByText("Esta integração não tem configuração nem segredo no manifesto."),
        ).toBeInTheDocument();
    });

    it("valida e renderiza textos em inglês quando en-US está ativo", () => {
        setLocale("en-US");
        const errors = validateValuesSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN, {
            endpoint: "",
            attempts: 9,
            notify: false,
            api_key: "",
        });
        expect(errors["endpoint"]).toBe("required field");
        expect(errors["api_key"]).toBe("enter the secret");
        expect(errors["attempts"]).toBe("maximum is 5");

        render(
            <I18nProvider>
                <FormTest configuration={{ type: "object", properties: {} }} />
            </I18nProvider>,
        );
        expect(
            screen.getByText("This integration has no configuration or secrets in the manifest."),
        ).toBeInTheDocument();
        setLocale("pt-BR");
    });
});
