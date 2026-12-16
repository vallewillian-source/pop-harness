import { describe, expect, it } from "vitest";
import { render } from "@testing-library/react";
import { DepartmentAvatar, departmentTone } from "./DepartmentAvatar";

describe("DepartmentAvatar", () => {
    it("renders the filled tone seal for the department", () => {
        const view = render(<DepartmentAvatar id="dep_reception" name="Reception" />);

        expect(view.container.querySelector(".poph-department-avatar")).not.toBeNull();
        expect(
            view.container.querySelector(".poph-department-avatar--tone-3"),
        ).not.toBeNull();
        expect(view.container.querySelector(".poph-department-avatar")?.textContent).toBe(
            "R",
        );
    });

    it("keeps the tone derived from the department id stable", () => {
        expect(departmentTone("dep_sales")).toBe(0);
        expect(departmentTone("dep_1")).toBe(1);
    });

    it("falls back to a placeholder initial for an empty name", () => {
        const view = render(<DepartmentAvatar id="dep_sales" name="  " />);

        expect(view.container.querySelector(".poph-department-avatar")?.textContent).toBe(
            "?",
        );
    });
});
