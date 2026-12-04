
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { I18nProvider, setLocale } from "../i18n";

afterEach(() => {
    setLocale("en-US");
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
            description: "The echo only has the mode that reverses the text.",
        },
    },
};

const SCHEMA_PLUGIN: SchemaObject = {
    type: "object",
    properties: {
        endpoint: { type: "string", description: "URL of the plugin service." },
        attempts: { type: "integer", minimum: 1, maximum: 5, default: 3 },
        notify: { type: "boolean", default: false },
    },
    required: ["endpoint"],
};
const SECRETS_PLUGIN: SchemaObject = {
    type: "object",
    properties: {
        api_key: { type: "string", title: "API key", description: "Plugin credential." },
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

describe("FormSchema", () => {
    it("draws the example plugin schema with no per-integration code", () => {
        render(<FormTest configuration={SCHEMA_ECO} />);

        expect(screen.getByLabelText(/Mode/)).toHaveValue("inverter");
        expect(screen.getByText("The echo only has the mode that reverses the text.")).toBeInTheDocument();
        expect(valuesInitials(SCHEMA_ECO, null)).toEqual({ mode: "inverter" });
    });

    it("separates public configuration from secret, and the secret is a password field", async () => {
        const user = userEvent.setup();
        render(<FormTest configuration={SCHEMA_PLUGIN} secrets={SECRETS_PLUGIN} />);

        const key = screen.getByLabelText(/API key/);
        expect(key).toHaveAttribute("type", "password");
        expect(key).toHaveValue("");

        await user.type(key, "test-secret");
        expect(screen.queryByText("test-secret")).not.toBeInTheDocument();

        const fields = fieldsSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN);
        expect(fields.map((field) => [field.name, field.secret])).toEqual([
            ["endpoint", false],
            ["attempts", false],
            ["notify", false],
            ["api_key", true],
        ]);
    });

    it("requires the required field and the required secret before sending", () => {
        const errors = validateValuesSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN, {
            endpoint: "",
            attempts: 3,
            notify: false,
            api_key: "",
        });

        expect(errors["endpoint"]).toBe("required field");
        expect(errors["api_key"]).toBe("enter the secret");

        const completos = validateValuesSchema(SCHEMA_PLUGIN, SECRETS_PLUGIN, {
            endpoint: "https://plugin.example",
            attempts: 3,
            notify: false,
            api_key: "key",
        });
        expect(completos).toEqual({});
    });

    it("a new schema generates the form without touching the Console", async () => {
        const user = userEvent.setup();
        const schemaSms: SchemaObject = {
            type: "object",
            properties: {
                sender: { type: "string", title: "Sender", description: "Number that sends." },
                priority: { type: "string", enum: ["normal", "high"], default: "normal" },
                copy: { type: "boolean", title: "Send a copy to the operator" },
            },
            required: ["sender"],
        };
        render(<FormTest configuration={schemaSms} />);

        await user.type(screen.getByLabelText(/Sender/), "5511999999999");
        await user.selectOptions(screen.getByLabelText("Priority"), "high");
        await user.click(screen.getByLabelText("Send a copy to the operator"));

        expect(screen.getByLabelText(/Sender/)).toHaveValue("5511999999999");
        expect(screen.getByLabelText("Priority")).toHaveValue("high");
        expect(screen.getByLabelText("Send a copy to the operator")).toBeChecked();
    });

    it("refuses a value outside the enum and a number outside the range", () => {
        const outsideEnum = validateValuesSchema(SCHEMA_ECO, null, { mode: "other" });
        expect(outsideEnum["mode"]).toContain("use one of these values: inverter");

        const outsideRange = validateValuesSchema(SCHEMA_PLUGIN, null, {
            endpoint: "https://plugin.example",
            attempts: 9,
        });
        expect(outsideRange["attempts"]).toBe("maximum is 5");

        const fracionado = validateValuesSchema(SCHEMA_PLUGIN, null, {
            endpoint: "https://plugin.example",
            attempts: 2.5,
        });
        expect(fracionado["attempts"]).toBe("enter an integer");
    });

    it("draws a boolean as a checkbox and warns when the schema has no field", async () => {
        const user = userEvent.setup();
        render(<FormTest configuration={SCHEMA_PLUGIN} iniciais={{ endpoint: "", notify: false }} />);

        const notify = screen.getByLabelText("Notify");
        expect(notify).not.toBeChecked();
        await user.click(notify);
        expect(notify).toBeChecked();

        render(<FormTest configuration={{ type: "object", properties: {} }} />);
        expect(
            screen.getByText("This integration has no configuration or secrets in the manifest."),
        ).toBeInTheDocument();
    });

    it("validates and renders the error texts in en-US", () => {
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
    });
});
