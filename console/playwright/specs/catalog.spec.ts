import { randomUUID } from "node:crypto";
import { expect, test, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import { ApiError } from "../harness/api";
import { createCategory, createProduct, type JsonRecord } from "../harness/seed";
import { CatalogPage } from "../pages/catalog";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface CategoryRecord {
    id: string;
    name: string;
    description: string;
    status: string;
}

interface ProductRecord {
    id: string;
    name: string;
    category_id: string;
    price_cents: number;
}

async function listCategories(org: E2eOrg): Promise<CategoryRecord[]> {
    const body = await org.api.request<{ items: CategoryRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/categories?limit=200`,
        org.token,
    );
    return body.items;
}

async function getStatus(org: E2eOrg, path: string): Promise<number> {
    try {
        await org.api.request<JsonRecord>("GET", path, org.token);
        return 200;
    } catch (error) {
        if (error instanceof ApiError) {
            return error.status;
        }
        throw error;
    }
}

test("[CAT-01] deletes a category with a linked product using force confirmation @smoke", async ({
    page,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const categoryName = `CAT01 category ${suffix}`;
    const productName = `CAT01 product ${suffix}`;
    const category = await createCategory(org.api, org.token, org.id, {
        name: categoryName,
        description: `CAT01 description ${suffix}`,
    });
    const product = await createProduct(org.api, org.token, org.id, {
        name: productName,
        categoryId: category.id,
        description: `CAT01 product description ${suffix}`,
        priceCents: 4250,
    });
    await tokenLogin(page, org.token);
    const catalog = new CatalogPage(page, org.api.baseUrl);
    await catalog.gotoCategories(org.id);
    await expect(page.getByText(categoryName).first()).toBeVisible({ timeout: 30_000 });
    await catalog.openCategoryActions(categoryName, t("catalog.deleteCategory"));
    await page.getByRole("menuitem", { name: t("catalog.deleteCategory") }).click();
    const dialog = catalog.deleteCategoryDialog(categoryName);
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    await expect(
        dialog.getByText(
            t("catalog.deleteCategoryProducts", { count: 1, names: productName }),
        ),
    ).toBeVisible({ timeout: 15_000 });
    await catalog.confirmationInput(dialog, categoryName).fill(categoryName);
    await catalog.deleteCategoryConfirmButton(dialog).click();
    await expect(dialog.getByText(t("orgs.deleteRefusedTitle"))).toBeVisible({
        timeout: 30_000,
    });
    await expect
        .poll(() => getStatus(org, `/admin/v1/orgs/${org.id}/categories/${category.id}`), {
            timeout: 30_000,
        })
        .toBe(200);
    await catalog.checkForce(dialog, t("catalog.deleteCategoryForceOne"));
    await catalog.deleteCategoryConfirmButton(dialog).click();
    await expect(dialog).toBeHidden({ timeout: 30_000 });
    await expect(page.getByText(t("catalog.deletedCategory"))).toBeVisible({
        timeout: 30_000,
    });
    await expect
        .poll(() => getStatus(org, `/admin/v1/orgs/${org.id}/categories/${category.id}`), {
            timeout: 30_000,
        })
        .toBe(404);
    await expect
        .poll(() => getStatus(org, `/admin/v1/orgs/${org.id}/products/${product.id}`), {
            timeout: 30_000,
        })
        .toBe(404);
    await expect.poll(() => page.getByText(categoryName).count(), { timeout: 30_000 }).toBe(0);
});

test("[CAT-02] creates and edits a category in the catalog", async ({
    page,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const categoryName = `CAT02 category ${suffix}`;
    const description = `CAT02 description ${suffix}`;
    const nextName = `CAT02 renamed ${suffix}`;
    const nextDescription = `CAT02 renamed description ${suffix}`;
    await tokenLogin(page, org.token);
    const catalog = new CatalogPage(page, org.api.baseUrl);
    await catalog.gotoCategories(org.id);
    await catalog.createCategory(categoryName, description);
    await expect
        .poll(
            async () => {
                const categories = await listCategories(org);
                return categories.find((category) => category.name === categoryName)?.id ?? "";
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    const categoryId = (await listCategories(org)).find(
        (category) => category.name === categoryName,
    )!.id;
    await catalog.editCategory(categoryName, nextName, nextDescription);
    await expect(page.getByText(nextName).first()).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const categories = await listCategories(org);
                const found = categories.find((category) => category.id === categoryId);
                return found?.name === nextName && found.description === nextDescription;
            },
            { timeout: 30_000 },
        )
        .toBe(true);
});

test("[CAT-03] creates, searches, edits and deletes a product in the catalog", async ({
    page,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const category = await createCategory(org.api, org.token, org.id, {
        name: `CAT03 category ${suffix}`,
    });
    const productName = `CAT03 product ${suffix}`;
    await tokenLogin(page, org.token);
    const catalog = new CatalogPage(page, org.api.baseUrl);
    await catalog.gotoProducts(org.id);
    await catalog.createProduct(
        category.id,
        productName,
        `CAT03 description ${suffix}`,
        "42.50",
    );
    await expect(page.getByText(productName).first()).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const body = await org.api.request<{ items: ProductRecord[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/products?all=true`,
                    org.token,
                );
                const found = body.items.find((item) => item.name === productName);
                return found?.id ?? "";
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    const productsNow = await org.api.request<{ items: ProductRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/products?all=true`,
        org.token,
    );
    const productId = productsNow.items.find((item) => item.name === productName)!.id;
    await expect
        .poll(
            async () => {
                const body = await org.api.request<{ items: ProductRecord[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/products?all=true`,
                    org.token,
                );
                const found = body.items.find((item) => item.id === productId);
                return found?.category_id === category.id && found.price_cents === 4250;
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await catalog.productSearchInput().fill(productName);
    await expect(page.getByText(productName).first()).toBeVisible({ timeout: 30_000 });
    await expect(catalog.productEditButton(productName)).toBeVisible({ timeout: 30_000 });
    await catalog.productEditButton(productName).click();
    await expect(catalog.productDrawer()).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(() => catalog.productNameInput().inputValue(), { timeout: 15_000 })
        .toBe(productName);
    await catalog.productPriceInput().fill("50.00");
    await catalog.productSaveButton().click();
    await expect(catalog.productDrawer()).toBeHidden({ timeout: 30_000 });
    await expect(page.getByText(t("catalog.savedProduct"))).toBeVisible({
        timeout: 30_000,
    });
    await expect
        .poll(
            async () => {
                const body = await org.api.request<{ items: ProductRecord[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/products?all=true`,
                    org.token,
                );
                const found = body.items.find((item) => item.id === productId);
                return found?.price_cents ?? 0;
            },
            { timeout: 30_000 },
        )
        .toBe(5000);
    await catalog.openProductActions(productName, t("catalog.deleteProduct"));
    await page.getByRole("menuitem", { name: t("catalog.deleteProduct") }).click();
    const dialog = catalog.deleteProductDialog(productName);
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    await catalog.confirmationInput(dialog, productName).fill(productName);
    await catalog.deleteProductConfirmButton(dialog).click();
    await expect(dialog).toBeHidden({ timeout: 30_000 });
    await expect(page.getByText(t("catalog.deletedProduct"))).toBeVisible({
        timeout: 30_000,
    });
    await expect
        .poll(() => getStatus(org, `/admin/v1/orgs/${org.id}/products/${productId}`), {
            timeout: 30_000,
        })
        .toBe(404);
});
