import { useState } from "react";
import { IconCopy, IconExternalLink, SofaButton, SofaTabSwitcher } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import {
    MCP_CLIENTS,
    MCP_CLIENT_LABEL,
    mcpSnippets,
    type McpClient,
    type McpCopyHandler,
} from "./mcpSnippets";

export type McpConnectProps = {
    endpointUrl: string;
    onCopy: McpCopyHandler;
    docsUrl: string;
};

export function McpConnect({ endpointUrl, onCopy, docsUrl }: McpConnectProps) {
    const { translate: t } = useI18n();
    const [client, setClient] = useState<McpClient>("claude-code");
    const snippets = mcpSnippets(client, endpointUrl);

    return (
        <section className="poph-co-panel poph-mcp-panel" aria-labelledby="poph-mcp-connect">
            <div className="poph-co-panel__head">
                <div>
                    <h2 id="poph-mcp-connect" className="poph-co-panel__title">
                        {t("company.mcpConnectTitle")}
                    </h2>
                    <p className="poph-co-muted poph-co-panel__subtitle">
                        {t("company.mcpConnectBody")}
                    </p>
                </div>
            </div>

            <SofaTabSwitcher
                label={t("company.mcpClientsLabel")}
                value={client}
                onChange={(value) => setClient(value as McpClient)}
                tabs={MCP_CLIENTS.map((id) => ({
                    id,
                    label: t(MCP_CLIENT_LABEL[id]),
                }))}
            />

            <div className="poph-mcp-snippets">
                {snippets.map((snippet) => {
                    const name = t(snippet.labelKey);
                    return (
                        <article key={snippet.id} className="poph-mcp-snippet">
                            <div className="poph-mcp-snippet__head">
                                <span className="poph-mcp-snippet__label">{name}</span>
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    icon={<IconCopy size={14} aria-hidden="true" />}
                                    onClick={() =>
                                        onCopy(snippet.content, "company.mcpSnippetCopied", {
                                            name,
                                        })
                                    }
                                >
                                    {t("company.mcpCopySnippet")}
                                </SofaButton>
                            </div>
                            <pre className="poph-mcp-snippet__code">
                                <code>{snippet.content}</code>
                            </pre>
                        </article>
                    );
                })}
            </div>

            <div className="poph-mcp-docs">
                <span className="poph-mcp-docs__title">{t("company.mcpDocsTitle")}</span>
                <a
                    className="poph-mcp-docs__link"
                    href={docsUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                >
                    {t("company.mcpDocsLink")}
                    <IconExternalLink size={14} aria-hidden="true" />
                </a>
            </div>
        </section>
    );
}
