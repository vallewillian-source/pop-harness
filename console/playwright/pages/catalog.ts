import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class CatalogPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoProducts(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/products`);
    }

    async gotoCategories(orgId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/products/categories`,
        );
    }

    newProductButton(): Locator {
        return this.page.getByRole("button", {
            name: new RegExp(escapeRegExp(t("catalog.newProduct"))),
        });
    }

    newCategoryButton(): Locator {
        return this.page.getByRole("button", {
            name: new RegExp(escapeRegExp(t("catalog.newCategory"))),
        });
    }

    productSearchInput(): Locator {
        return this.page.getByLabel(t("catalog.productSearchLabel"));
    }

    categoryDrawer(): Locator {
        return this.page.getByRole("dialog", {
            name: new RegExp(
                `${escapeRegExp(t("catalog.categoryNewTitle"))}|${escapeRegExp(t("catalog.categoryEditTitle"))}`,
            ),
        });
    }

    categoryNameInput(): Locator {
        return this.categoryDrawer().getByLabel(t("catalog.categoryName"));
    }

    categoryDescriptionInput(): Locator {
        return this.categoryDrawer().getByLabel(t("catalog.categoryDescription"));
    }

    categoryCreateButton(): Locator {
        return this.categoryDrawer().getByRole("button", {
            name: t("catalog.createCategory"),
            exact: true,
        });
    }

    categorySaveButton(): Locator {
        return this.categoryDrawer().getByRole("button", {
            name: t("catalog.saveChanges"),
            exact: true,
        });
    }

    async createCategory(name: string, description: string): Promise<void> {
        await expect(this.newCategoryButton().first()).toBeVisible({ timeout: 30_000 });
        await this.newCategoryButton().first().click();
        await expect(this.categoryDrawer()).toBeVisible({ timeout: 15_000 });
        await this.categoryNameInput().fill(name);
        await this.categoryDescriptionInput().fill(description);
        await this.categoryCreateButton().click();
        await expect(this.categoryDrawer()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(t("catalog.createdCategory"))).toBeVisible({
            timeout: 30_000,
        });
        await expect(this.page.getByText(name).first()).toBeVisible({ timeout: 30_000 });
    }

    categoryEditButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("catalog.editNamed", { name }),
        });
    }

    async editCategory(name: string, nextName: string, nextDescription: string): Promise<void> {
        await expect(this.categoryEditButton(name)).toBeVisible({ timeout: 30_000 });
        await this.categoryEditButton(name).click();
        await expect(this.categoryDrawer()).toBeVisible({ timeout: 15_000 });
        await expect
            .poll(() => this.categoryNameInput().inputValue(), { timeout: 15_000 })
            .toBe(name);
        await this.categoryNameInput().fill(nextName);
        await this.categoryDescriptionInput().fill(nextDescription);
        await this.categorySaveButton().click();
        await expect(this.categoryDrawer()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(t("catalog.savedCategory"))).toBeVisible({
            timeout: 30_000,
        });
    }

    categoryActionsButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("catalog.categoryActions", { name }),
        });
    }

    productDrawer(): Locator {
        return this.page.getByRole("dialog", {
            name: new RegExp(
                `${escapeRegExp(t("catalog.productNewTitle"))}|${escapeRegExp(t("catalog.productEditTitle"))}|${escapeRegExp(t("catalog.productAdvancedTitle"))}`,
            ),
        });
    }

    productCategorySelect(): Locator {
        return this.productDrawer().getByLabel(t("catalog.fieldCategory"));
    }

    productNameInput(): Locator {
        return this.productDrawer().getByLabel(t("catalog.fieldName"));
    }

    productDescriptionInput(): Locator {
        return this.productDrawer().getByLabel(t("catalog.fieldDescription"));
    }

    productPriceInput(): Locator {
        return this.productDrawer().getByLabel(t("catalog.fieldPrice"));
    }

    productCreateButton(): Locator {
        return this.productDrawer().getByRole("button", {
            name: t("catalog.createProduct"),
            exact: true,
        });
    }

    productSaveButton(): Locator {
        return this.productDrawer().getByRole("button", {
            name: t("catalog.saveChanges"),
            exact: true,
        });
    }

    async createProduct(
        categoryId: string,
        name: string,
        description: string,
        price: string,
    ): Promise<void> {
        await expect(this.newProductButton().first()).toBeVisible({ timeout: 30_000 });
        await this.newProductButton().first().click();
        await expect(this.productDrawer()).toBeVisible({ timeout: 15_000 });
        await this.productCategorySelect().selectOption(categoryId);
        await this.productNameInput().fill(name);
        await this.productDescriptionInput().fill(description);
        await this.productPriceInput().fill(price);
        await this.productCreateButton().click();
        await expect(this.productDrawer()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(t("catalog.createdProduct"))).toBeVisible({
            timeout: 30_000,
        });
    }

    productEditButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("catalog.editNamed", { name }),
        });
    }

    productActionsButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("catalog.productActions", { name }),
        });
    }

    async openMenuWithItem(trigger: Locator, itemLabel: string): Promise<void> {
        await expect(trigger).toBeVisible({ timeout: 30_000 });
        await expect
            .poll(
                async () => {
                    if ((await this.page.getByRole("menuitem", { name: itemLabel }).count()) === 0) {
                        await trigger.click({ timeout: 5_000 }).catch(() => undefined);
                    }
                    return this.page.getByRole("menuitem", { name: itemLabel }).count();
                },
                { timeout: 30_000 },
            )
            .toBeGreaterThan(0);
    }

    async openProductActions(name: string, itemLabel: string): Promise<void> {
        await this.openMenuWithItem(this.productActionsButton(name), itemLabel);
    }

    async openCategoryActions(name: string, itemLabel: string): Promise<void> {
        await this.openMenuWithItem(this.categoryActionsButton(name), itemLabel);
    }

    deleteCategoryDialog(name: string): Locator {
        return this.page.getByRole("dialog", {
            name: t("catalog.deleteCategoryTitle", { name }),
        });
    }

    deleteProductDialog(name: string): Locator {
        return this.page.getByRole("dialog", {
            name: t("catalog.deleteProductTitle", { name }),
        });
    }

    confirmationInput(dialog: Locator, name: string): Locator {
        return dialog.getByLabel(new RegExp(escapeRegExp(name)));
    }

    async checkForce(dialog: Locator, label: string): Promise<void> {
        await dialog.getByText(label).click();
        await expect(
            dialog.getByRole("checkbox", { name: new RegExp(escapeRegExp(label)) }),
        ).toBeChecked({ timeout: 15_000 });
    }

    deleteCategoryConfirmButton(dialog: Locator): Locator {
        return dialog.getByRole("button", {
            name: t("catalog.deleteCategoryConfirm"),
            exact: true,
        });
    }

    deleteProductConfirmButton(dialog: Locator): Locator {
        return dialog.getByRole("button", {
            name: t("catalog.deleteProductConfirm"),
            exact: true,
        });
    }
}
