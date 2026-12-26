import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
import { ContactAvatar, contactInitials } from "./ContactAvatar";

let objectUrlSequence = 0;

function installObjectUrls(): void {
    objectUrlSequence = 0;
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: vi.fn(() => `blob:contact-avatar-${++objectUrlSequence}`),
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: vi.fn(),
    });
}

beforeEach(() => {
    installObjectUrls();
    clearAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    setToken(null);
    vi.unstubAllGlobals();
});

describe("contactInitials", () => {
    it("derives initials from the first and last words", () => {
        expect(contactInitials("Alice Novak")).toBe("AN");
        expect(contactInitials("Alice Maria Novak")).toBe("AN");
        expect(contactInitials("Alice")).toBe("A");
        expect(contactInitials("  ")).toBe("?");
    });
});

describe("ContactAvatar", () => {
    it("renders the initials without fetching when there is no avatar version", () => {
        const server = new FakeServer().install();
        const { container } = render(
            <ContactAvatar orgId="org_1" contactId="ct_1" name="Alice Novak" version={null} size={72} />,
        );
        expect(screen.getByText("AN")).toBeInTheDocument();
        expect(container.querySelector("img")).toBeNull();
        expect(container.querySelector(".poph-contact-avatar")).toHaveAttribute("data-has-image", "false");
        expect(container.querySelector(".poph-contact-avatar")).toHaveAttribute("data-size", "72");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(0);
    });

    it("loads the contact photo from the contact route and falls back on error", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/contacts/ct_1/avatar", {
                status: 200,
                text: "image-bytes",
                headers: { "cache-control": "private, max-age=60" },
            })
            .install();
        const { container } = render(
            <ContactAvatar
                orgId="org_1"
                contactId="ct_1"
                name="Alice Novak"
                version="v1"
                size={36}
            />,
        );
        const image = await waitFor(() => {
            const found = container.querySelector("img");
            if (found === null) throw new Error("image not ready");
            return found;
        });
        expect(image).toHaveAttribute("src", "blob:contact-avatar-1");
        expect(image).toHaveAttribute("alt", "");
        expect(container.querySelector(".poph-contact-avatar")).toHaveAttribute("data-has-image", "true");
        expect(server.callsFor("GET", "/contacts/ct_1/avatar")).toHaveLength(1);

        fireEvent.error(image);
        expect(await screen.findByText("AN")).toBeInTheDocument();
        expect(container.querySelector("img")).toBeNull();
        expect(container.querySelector(".poph-contact-avatar")).toHaveAttribute("data-has-image", "false");
    });
});
