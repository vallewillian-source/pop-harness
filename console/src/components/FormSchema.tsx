
import {
    SofaCheckbox,
    SofaField,
    SofaInput,
    SofaSelect,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { translate, useI18n } from "../i18n";

export type PropertySchema = {
    type?: string;
    title?: string;
    description?: string;
    format?: string;
    enum?: unknown[];
    default?: unknown;
    minimum?: number;
    maximum?: number;
};

export type SchemaObject = {
    type?: string;
    properties?: Record<string, PropertySchema>;
    required?: string[];
};

export type ValuesSchema = Record<string, unknown>;

type Field = {
    name: string;
    property: PropertySchema;
    required: boolean;
    secret: boolean;
};

export type StateSecrets = {
    filled?: string[] | null;
    removed?: string[];
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function labelField(name: string, property: PropertySchema): string {
    if (property.title && property.title.trim() !== "") return property.title;
    const espacado = name.replace(/[_-]+/g, " ").trim();
    return espacado.charAt(0).toUpperCase() + espacado.slice(1);
}

export function fieldsSchema(
    configuration: SchemaObject | null | undefined,
    secrets: SchemaObject | null | undefined,
): Field[] {
    const publicos = Object.entries(configuration?.properties ?? {}).map(([name, property]) => ({
        name,
        property,
        required: (configuration?.required ?? []).includes(name),
        secret: property.format === "password",
    }));
    const names = new Set(publicos.map((field) => field.name));
    const ocultos = Object.entries(secrets?.properties ?? {})
        .filter(([name]) => !names.has(name))
        .map(([name, property]) => ({
            name,
            property,
            required: (secrets?.required ?? []).includes(name),
            secret: true,
        }));
    return [...publicos, ...ocultos];
}

export function valuesInitials(
    configuration: SchemaObject,
    secrets: SchemaObject | null,
): ValuesSchema {
    const values: ValuesSchema = {};
    for (const field of fieldsSchema(configuration, secrets)) {
        values[field.name] = field.secret ? "" : (field.property.default ?? "");
    }
    return values;
}

function empty(value: unknown): boolean {
    return (
        value === undefined || value === null || (typeof value === "string" && value.trim() === "")
    );
}

export function validateValuesSchema(
    configuration: SchemaObject | null | undefined,
    secrets: SchemaObject | null,
    values: ValuesSchema,
    stateSecrets: StateSecrets = {},
): Record<string, string> {
    const errors: Record<string, string> = {};
    const filled = stateSecrets.filled ?? [];
    const removed = stateSecrets.removed ?? [];
    for (const field of fieldsSchema(configuration, secrets)) {
        const value = values[field.name];
        const alreadyStored =
            field.secret && filled.includes(field.name) && !removed.includes(field.name);
        if (
            field.required &&
            !alreadyStored &&
            (field.property.type === "boolean" ? value !== true : empty(value))
        ) {
            errors[field.name] = field.secret
                ? translate("integrations.schemaValidationSecretRequired")
                : translate("integrations.schemaValidationFieldRequired");
            continue;
        }
        const options = field.property.enum;
        if (options && !empty(value) && !options.some((option) => String(option) === String(value))) {
            errors[field.name] = translate("integrations.schemaValidationEnum", {
                options: options.map(String).join(", "),
            });
            continue;
        }
        const numerico =
            field.property.type === "number" || field.property.type === "integer";
        if (numerico && !empty(value)) {
            const number = Number(value);
            if (Number["isNaN"](number)) {
                errors[field.name] = translate("integrations.schemaValidationNumber");
                continue;
            }
            if (field.property.type === "integer" && !Number.isInteger(number)) {
                errors[field.name] = translate("integrations.schemaValidationInteger");
                continue;
            }
            if (field.property.minimum !== undefined && number < field.property.minimum) {
                errors[field.name] = translate("integrations.schemaValidationMin", {
                    min: field.property.minimum,
                });
                continue;
            }
            if (field.property.maximum !== undefined && number > field.property.maximum) {
                errors[field.name] = translate("integrations.schemaValidationMax", {
                    max: field.property.maximum,
                });
            }
        }
    }
    return errors;
}

export function valuesConfiguration(
    configuration: SchemaObject,
    values: ValuesSchema,
): Record<string, unknown> {
    const configurationSent: Record<string, unknown> = {};
    for (const field of fieldsSchema(configuration, null)) {
        if (field.secret) continue;
        const value = values[field.name];
        if (field.property.type === "boolean") {
            configurationSent[field.name] = value === true;
            continue;
        }
        if (empty(value)) continue;
        if (field.property.type === "number" || field.property.type === "integer") {
            const number = Number(value);
            if (Number.isFinite(number)) configurationSent[field.name] = number;
            continue;
        }
        configurationSent[field.name] = String(value);
    }
    return configurationSent;
}

export function valuesSecrets(
    secrets: SchemaObject | null,
    values: ValuesSchema,
    removed: string[] = [],
): Record<string, string> {
    const sent: Record<string, string> = {};
    for (const name of Object.keys(secrets?.properties ?? {})) {
        if (removed.includes(name)) {
            sent[name] = "";
            continue;
        }
        const value = values[name];
        if (empty(value)) continue;
        sent[name] = String(value);
    }
    return sent;
}

export function valuesIntegration(
    configuration: SchemaObject,
    secrets: SchemaObject | null,
    stored: Record<string, unknown> | null | undefined,
): ValuesSchema {
    return { ...valuesInitials(configuration, secrets), ...(stored ?? {}) };
}

export type FormSchemaProps = {
    configuration: SchemaObject;
    secrets?: SchemaObject | null;
    values: ValuesSchema;
    onChange: (name: string, value: unknown) => void;
    errors?: Record<string, string>;
    idPrefix: string;
    onlyRead?: boolean;
    secretsState?: StateSecrets;
    onToggleRemoval?: (name: string, remove: boolean) => void;
};

export function FormSchema({
    configuration,
    secrets = null,
    values,
    onChange,
    errors = {},
    idPrefix,
    onlyRead = false,
    secretsState: stateSecrets = {},
    onToggleRemoval,
}: FormSchemaProps) {
    const { translate: t } = useI18n();
    const fields = fieldsSchema(configuration, secrets);
    const filled = stateSecrets.filled ?? [];
    const removed = stateSecrets.removed ?? [];
    if (fields.length === 0) {
        return (
            <p className="poph-mono-muted" style={{ margin: 0 }}>
                {t("integrations.schemaEmptyManifest")}
            </p>
        );
    }

    return (
        <div className="poph-stack">
            {fields.map((field) => {
                const id = `${idPrefix}-${field.name}`;
                const label = labelField(field.name, field.property);
                const hint = field.property.description;
                const error = errors[field.name];
                const value = values[field.name];
                const options = field.property.enum;
                const alreadyStored = field.secret && filled.includes(field.name);
                const unreadable = field.secret && stateSecrets.filled === null;
                const removing = field.secret && removed.includes(field.name);
                const hintSecret = !field.secret
                    ? hint
                    : removing
                      ? t("integrations.schemaSecretRemovingHint")
                      : alreadyStored
                        ? t("integrations.schemaSecretSavedHint")
                        : unreadable
                          ? t("integrations.schemaSecretUnreadableHint")
                          : hint;

                if (field.property.type === "boolean") {
                    return (
                        <SofaCheckbox
                            key={field.name}
                            label={label}
                            description={hint}
                            checked={value === true}
                            disabled={onlyRead}
                            error={!!error}
                            onChange={(event) => onChange(field.name, event.target.checked)}
                        />
                    );
                }

                return (
                    <div key={field.name} className="poph-stack" style={{ gap: 4 }}>
                        <SofaField
                            label={label}
                            hint={hintSecret}
                            error={error}
                            required={field.required && !alreadyStored}
                            htmlFor={id}
                        >
                            {(control) => {
                                const connections = withoutDescribedBy(control);
                                if (options) {
                                    return (
                                        <SofaSelect
                                            {...connections}
                                            disabled={onlyRead}
                                            value={typeof value === "string" ? value : ""}
                                            onChange={(event) =>
                                                onChange(field.name, event.target.value)
                                            }
                                        >
                                            <option value="">{t("integrations.schemaSelectChoose")}</option>
                                            {options.map((option) => (
                                                <option key={String(option)} value={String(option)}>
                                                    {String(option)}
                                                </option>
                                            ))}
                                        </SofaSelect>
                                    );
                                }
                                const numerico =
                                    field.property.type === "number" ||
                                    field.property.type === "integer";
                                return (
                                    <SofaInput
                                        {...connections}
                                        type={
                                            field.secret ? "password" : numerico ? "number" : "text"
                                        }
                                        inputMode={numerico ? "decimal" : undefined}
                                        autoComplete={field.secret ? "new-password" : "off"}
                                        disabled={onlyRead || removing}
                                        placeholder={
                                            field.secret
                                                ? alreadyStored
                                                    ? t("integrations.schemaSecretSavedPlaceholder")
                                                    : unreadable
                                                      ? t("integrations.schemaSecretUnreadablePlaceholder")
                                                      : t("integrations.schemaSecretDefaultPlaceholder")
                                                : undefined
                                        }
                                        value={
                                            value === undefined || value === null
                                                ? ""
                                                : String(value)
                                        }
                                        onChange={(event) =>
                                            onChange(field.name, event.target.value)
                                        }
                                    />
                                );
                            }}
                        </SofaField>
                        {field.secret && alreadyStored && !field.required && onToggleRemoval && (
                            <SofaCheckbox
                                label={t("integrations.schemaSecretRemoveCheckbox")}
                                checked={removing}
                                onChange={(event) =>
                                    onToggleRemoval(field.name, event.target.checked)
                                }
                            />
                        )}
                        {field.secret && alreadyStored && field.required && (
                            <span className="poph-mono-muted">
                                {t("integrations.schemaSecretRequiredNote")}
                            </span>
                        )}
                        {field.secret && !alreadyStored && unreadable && !onlyRead && (
                            <span className="poph-mono-muted">
                                {t("integrations.schemaSecretUnreadableNote")}
                            </span>
                        )}
                    </div>
                );
            })}
        </div>
    );
}
