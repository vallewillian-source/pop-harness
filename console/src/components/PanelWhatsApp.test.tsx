import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { FakeServer } from "../testing/server";
import { PanelWhatsApp } from "./PanelWhatsApp";
import type { Integration } from "../api/integrations";

const ORG = "org_panel_whatsapp";
const AGENT = "agent_panel_whatsapp";
const PHONE = "5511999990000";

function integrationFixture(): Integration {
    return {
        id: "int_panel",
        agent_id: AGENT,
        kind: "whatsapp",
        status: "active",
        connection_state: "awaiting_scan",
        version: 1,
        "has_secret": true,
        configuration: {},
    };
}

function servePanel(inbound: string) {
    const server = new FakeServer();
    server
        .respond("POST", "/whatsapp/qrcode", {
            status: 200,
            body: {
                qrcode: { base64: "qr-panel-1", count: 1 },
                state: "close",
                connection_state: "awaiting_scan",
                pairing_code: "ABCD2345",
                phone: PHONE,
                inbound,
            },
        })
        .respond("GET", "/whatsapp/state", {
            status: 200,
            body: {
                state: "open",
                connection_state: "connected",
                phone: PHONE,
                inbound,
            },
        })
        .install();
    return server;
}

function mount() {
    render(
        <PanelWhatsApp
            org={ORG}
            agent={AGENT}
            integration={integrationFixture()}
            onUpdateIntegration={() => undefined}
        />,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("PanelWhatsApp (WA-07)", () => {
    it("shows the API number, the inbound warning and the groups note", async () => {
        servePanel("not_configured");
        mount();

        expect(screen.getByText("The assistant ignores group messages.")).toBeInTheDocument();
        expect(screen.queryByText("Message receiving is not set up")).toBeNull();

        fireEvent.click(screen.getByRole("button", { name: "Connect / generate QR" }));

        expect(await screen.findByText(new RegExp(PHONE))).toBeInTheDocument();
        expect(
            screen.getByText("Message receiving is not set up"),
        ).toBeInTheDocument();
        expect(screen.getByText(/webhook_base_url/)).toBeInTheDocument();
        expect(screen.getByText(/ABCD2345/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Copy code" })).toBeInTheDocument();
    });

    it("shows the API number from state without the inbound warning when ready", async () => {
        servePanel("ready");
        mount();

        fireEvent.click(screen.getByRole("button", { name: "Check state" }));

        expect(await screen.findByText(new RegExp(PHONE))).toBeInTheDocument();
        expect(
            screen.queryByText("Message receiving is not set up"),
        ).toBeNull();
        expect(screen.getByText("The assistant ignores group messages.")).toBeInTheDocument();
    });
});
