jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import { render, screen, waitFor } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import { setToken } from "@console/api/client";
import { configurePlatform, platform } from "@console/platform";
import { ThemeProvider, darkTokens } from "../../theme";
import { DetailsOwnerCard } from "./DetailsOwnerCard";
import type { OwnerCardInfo } from "./detailsData";
import { dataImageUrls } from "../../platform/imageDataUrl";

const defaults = platform();

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;

type AvatarResponse = {
    status: number;
    bytes?: string;
};

function stubAvatarFetch(
    respond: (url: string) => AvatarResponse = () => ({ status: 200, bytes: "image-bytes" }),
) {
    const calls: string[] = [];
    const fetchMock = jest.fn(async (input: RequestInfo | URL) => {
        const url =
            typeof input === "string"
                ? input
                : input instanceof URL
                  ? input.toString()
                  : input.url;
        calls.push(url);
        const result = respond(url);
        return {
            status: result.status,
            ok: result.status >= 200 && result.status < 300,
            headers: new Headers({
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
            }),
            blob: async () => new Blob([result.bytes ?? ""]),
            arrayBuffer: async () => new TextEncoder().encode(result.bytes ?? "").buffer,
            text: async () => result.bytes ?? "",
        } as unknown as Response;
    });
    globalThis.fetch = fetchMock as unknown as typeof fetch;
    return { calls, fetchMock };
}

function agentOwner(overrides: {
    avatarVersion?: string | null;
    borderColor?: string | null;
} = {}): OwnerCardInfo {
    return {
        kind: "ai",
        title: "Bia",
        status: "AI replying on its own",
        tone: null,
        avatar: {
            identity: "agents",
            name: "Bia",
            agentId: "agent_1",
            avatarVersion: overrides.avatarVersion === undefined ? "ver_1" : overrides.avatarVersion,
            borderColor: overrides.borderColor === undefined ? "emerald" : overrides.borderColor,
        },
    };
}

function memberOwner(): OwnerCardInfo {
    return {
        kind: "human-other",
        title: "Marina Souza",
        status: "Human attendant",
        tone: null,
        avatar: { identity: "members", name: "Marina Souza" },
    };
}

function element(owner: OwnerCardInfo) {
    return (
        <ThemeProvider>
            <DetailsOwnerCard orgId="org_1" owner={owner} />
        </ThemeProvider>
    );
}

beforeEach(() => {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearAgentAvatarCache();
    configurePlatform(defaults);
    setToken(null);
});

describe("DetailsOwnerCard assistant avatar", () => {
    it("shows the assistant photo with the chosen emerald ring", async () => {
        const fetchStub = stubAvatarFetch();
        await render(element(agentOwner({ avatarVersion: "ver_1", borderColor: "emerald" })));

        const image = await screen.findByTestId("details-owner-avatar-image");
        expect(image.props.source).toEqual({ uri: "blob:avatar-1" });
        const avatar = screen.getByTestId("details-owner-avatar");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.pophAgentRingEmerald,
        );
        expect(fetchStub.calls).toHaveLength(1);
        expect(fetchStub.calls[0]).toContain("/admin/v1/orgs/org_1/agents/agent_1/avatar");
        expect(fetchStub.calls[0]).toContain("v=ver_1");
    });

    it("keeps initials with a valid ring when the assistant has no photo and the ring is unknown", async () => {
        const fetchStub = stubAvatarFetch();
        await render(element(agentOwner({ avatarVersion: null, borderColor: "unknown" })));

        const avatar = screen.getByTestId("details-owner-avatar");
        const style = StyleSheet.flatten(avatar.props.style);
        expect(style.borderColor).toBe(darkTokens.pophAgentRingBlue);
        expect(style.borderColor).toMatch(/^#[0-9a-f]{6}$/i);
        expect(screen.queryByTestId("details-owner-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });

    it("falls back to initials when the assistant photo request fails", async () => {
        const fetchStub = stubAvatarFetch(() => ({ status: 500, bytes: "boom" }));
        await render(element(agentOwner({ avatarVersion: "ver_1", borderColor: "teal" })));

        await waitFor(() => expect(fetchStub.calls).toHaveLength(1));
        expect(screen.queryByTestId("details-owner-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
    });

    it("loads the new assistant photo when the version changes", async () => {
        const fetchStub = stubAvatarFetch();
        const view = await render(
            element(agentOwner({ avatarVersion: "ver_1", borderColor: "teal" })),
        );
        const first = await screen.findByTestId("details-owner-avatar-image");
        expect(first.props.source).toEqual({ uri: "blob:avatar-1" });

        await view.rerender(element(agentOwner({ avatarVersion: "ver_2", borderColor: "teal" })));
        await waitFor(() => {
            const image = screen.getByTestId("details-owner-avatar-image");
            expect(image.props.source).toEqual({ uri: "blob:avatar-2" });
        });
        expect(fetchStub.calls).toHaveLength(2);
        expect(fetchStub.calls[1]).toContain("v=ver_2");
    });

    it("renders the assistant photo as a base64 data URL through the native image factory", async () => {
        configurePlatform({ imageUrls: dataImageUrls });
        const fetchStub = stubAvatarFetch();
        await render(element(agentOwner({ avatarVersion: "ver_1", borderColor: "amber" })));

        const image = await screen.findByTestId("details-owner-avatar-image");
        expect(image.props.source).toEqual({
            uri: "data:image/png;base64,aW1hZ2UtYnl0ZXM=",
        });
        expect(fetchStub.calls).toHaveLength(1);
        expect(fetchStub.calls[0]).toContain("/admin/v1/orgs/org_1/agents/agent_1/avatar");
    });

    it("keeps member initials without requesting an assistant photo", async () => {
        const fetchStub = stubAvatarFetch();
        await render(element(memberOwner()));

        const avatar = screen.getByTestId("details-owner-avatar");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.popIdentityMembers,
        );
        expect(screen.queryByTestId("details-owner-avatar-image")).toBeNull();
        expect(screen.getByText("MS")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });
});
