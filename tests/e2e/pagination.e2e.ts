import { expect, test } from "@playwright/test";

test("layout alone does not load another page, even when the first page is short", async ({ page }) => {
  await page.goto("/tests/e2e/harness.html?rowHeight=10");
  await expect(page.getByText("row 0", { exact: true })).toBeVisible();
  await page.waitForTimeout(800);
  await expect(page.getByTestId("list")).toHaveAttribute("data-count", "30");
});

test("programmatic scrolling does not load another page", async ({ page }) => {
  await page.goto("/tests/e2e/harness.html");
  await expect(page.getByText("row 0", { exact: true })).toBeVisible();
  await page.locator("[data-virtuoso-scroller]").evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await page.waitForTimeout(800);
  await expect(page.getByTestId("list")).toHaveAttribute("data-count", "30");
});

test("scrolling down to the end with the wheel loads one more page", async ({ page }) => {
  await page.goto("/tests/e2e/harness.html");
  await page.getByText("row 0", { exact: true }).hover();
  await page.mouse.wheel(0, 5000);
  await expect(page.getByTestId("list")).toHaveAttribute("data-count", "60");
  await page.waitForTimeout(500);
  await expect(page.getByTestId("list")).toHaveAttribute("data-count", "60");
});

test("the load more button loads one more page", async ({ page }) => {
  await page.goto("/tests/e2e/harness.html?rowHeight=10");
  await page.getByRole("button", { name: "加载更多..." }).click();
  await expect(page.getByTestId("list")).toHaveAttribute("data-count", "60");
});
