import type { OrgEventsStatus } from "@console/hooks/useOrgEvents";

const mockContext = {
    current: {
        orgId: "org_1",
        status: "open" as OrgEventsStatus,
        reconnect: jest.fn(),
    },
};

jest.mock("./OrgEventsProvider", () => ({
    useOrgEventsContext: () => mockContext.current,
}));

import { act, render, screen } from "@testing-library/react-native";
import { Text } from "react-native";
import {
    CONNECTION_BAR_SHOW_DELAY_MS,
    useConnectionBar,
} from "./useConnectionBar";

function Probe() {
    const { phase, showAction } = useConnectionBar();
    return <Text testID="probe">{`${phase}:${showAction ? "action" : "none"}`}</Text>;
}

function state(): string {
    return String(screen.getByTestId("probe").props.children);
}

async function advance(ms: number): Promise<void> {
    await act(async () => {
        jest.advanceTimersByTime(ms);
    });
}

async function setStatus(status: OrgEventsStatus, orgId = "org_1"): Promise<void> {
    mockContext.current = { ...mockContext.current, orgId, status };
    await view.rerender(<Probe />);
}

type View = Awaited<ReturnType<typeof render>>;
let view: View;

beforeEach(async () => {
    jest.useFakeTimers();
    mockContext.current = { orgId: "org_1", status: "open", reconnect: jest.fn() };
    view = await render(<Probe />);
});

afterEach(async () => {
    await view.unmount();
    jest.clearAllTimers();
    jest.useRealTimers();
});

describe("useConnectionBar", () => {
    it("stays hidden while connected and on a drop shorter than the delay", async () => {
        expect(state()).toBe("hidden:none");
        await setStatus("retrying");
        await advance(1000);
        expect(state()).toBe("hidden:none");
        await setStatus("open");
        await advance(1000);
        expect(state()).toBe("hidden:none");
    });

    it("shows the first connection after the 1.2 s delay", async () => {
        await setStatus("connecting");
        await advance(CONNECTION_BAR_SHOW_DELAY_MS - 1);
        expect(state()).toBe("hidden:none");
        await advance(1);
        expect(state()).toBe("connecting:none");
    });

    it("shows reconnecting after the delay and keeps it visible at least 800 ms", async () => {
        await setStatus("retrying");
        await advance(CONNECTION_BAR_SHOW_DELAY_MS - 1);
        expect(state()).toBe("hidden:none");
        await advance(1);
        expect(state()).toBe("reconnecting:none");
        await setStatus("open");
        await advance(799);
        expect(state()).toBe("reconnecting:none");
        await advance(1);
        expect(state()).toBe("hidden:none");
    });

    it("keeps a visible bar for the remaining minimum time when the stream opens", async () => {
        await setStatus("retrying");
        await advance(CONNECTION_BAR_SHOW_DELAY_MS);
        expect(state()).toBe("reconnecting:none");
        await advance(300);
        await setStatus("open");
        await advance(499);
        expect(state()).toBe("reconnecting:none");
        await advance(1);
        expect(state()).toBe("hidden:none");
    });

    it("shows a failure immediately", async () => {
        await setStatus("failed");
        expect(state()).toBe("failed:none");
        await setStatus("open");
        await advance(799);
        expect(state()).toBe("failed:none");
        await advance(1);
        expect(state()).toBe("hidden:none");
    });

    it("adds the try-now action after 10 s of reconnecting", async () => {
        await setStatus("retrying");
        await advance(CONNECTION_BAR_SHOW_DELAY_MS);
        expect(state()).toBe("reconnecting:none");
        await advance(10_000 - CONNECTION_BAR_SHOW_DELAY_MS - 1);
        expect(state()).toBe("reconnecting:none");
        await advance(1);
        expect(state()).toBe("reconnecting:action");
    });

    it("resets timers and visibility when the organization changes", async () => {
        await setStatus("retrying");
        await advance(1000);
        await setStatus("retrying", "org_2");
        await advance(1000);
        expect(state()).toBe("hidden:none");
        await advance(CONNECTION_BAR_SHOW_DELAY_MS - 1000);
        expect(state()).toBe("reconnecting:none");

        await setStatus("failed", "org_2");
        expect(state()).toBe("failed:none");
        await setStatus("open", "org_3");
        expect(state()).toBe("hidden:none");
    });
});
