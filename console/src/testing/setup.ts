
import { afterEach, beforeEach } from "vitest";
import { cleanup, configure } from "@testing-library/react";
import "@testing-library/jest-dom/vitest";
import { setLocale } from "../i18n";
import { resetAssistantThreadMemory } from "../components/assistant/threadMemory";

configure({ asyncUtilTimeout: 5_000 });

if (typeof Element !== "undefined" && !Element.prototype.scrollIntoView) {
    Element.prototype.scrollIntoView = function scrollIntoView(): void {};
}

beforeEach(() => {
    setLocale("en-US");
});

afterEach(() => {
    cleanup();
    resetAssistantThreadMemory();
});
